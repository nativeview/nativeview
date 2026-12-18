// Qt 6 Widgets `nv.glass` component: `QGraphicsBlurEffect` frosted glass wash + tint + dual-angle
// `QLinearGradient` specular rim highlight behind an unblurred child container.
#include <nv/glass/qt/component.hpp>
#include <nv/glass/spec.hpp>

#include <QGraphicsBlurEffect>
#include <QGraphicsOpacityEffect>
#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPointer>
#include <QWidget>

#include <algorithm>
#include <unordered_map>

namespace nv::glass_qt {

namespace {

class NvQtGlassBackdrop final : public QWidget {
 public:
  explicit NvQtGlassBackdrop(QWidget* parent = nullptr) : QWidget(parent) {
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAttribute(Qt::WA_TranslucentBackground, true);
    setAttribute(Qt::WA_TransparentForMouseEvents, true);
    blur_ = new QGraphicsBlurEffect(this);
    setGraphicsEffect(blur_);
  }

  void sync_state(const glass_cxx::GlassSurfaceState& next) {
    state_ = next;
    const auto optics = state_.row.optics();
    if (blur_ != nullptr) {
      blur_->setBlurRadius(static_cast<qreal>(optics.blur_sigma));
      blur_->setEnabled(state_.has_effect() && optics.blur_sigma > 0.0f);
    }
    update();
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (!state_.has_effect()) return;
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, true);
    const QRectF r = rect();
    const qreal cr = static_cast<qreal>(state_.clamped_radius(static_cast<float>(r.width()), static_cast<float>(r.height())));
    QPainterPath path;
    if (cr > 0.0) path.addRoundedRect(r, cr, cr);
    else path.addRect(r);
    const auto optics = state_.row.optics();
    const int wash_a = static_cast<int>(std::clamp((optics.base_tint_alpha + 0.10f) * 255.0f, 12.0f, 140.0f));
    p.fillPath(path, QColor(246, 249, 255, wash_a));
  }

 private:
  QGraphicsBlurEffect* blur_ = nullptr;
  glass_cxx::GlassSurfaceState state_{};
};

class NvQtGlassRimLayer final : public QWidget {
 public:
  explicit NvQtGlassRimLayer(QWidget* parent = nullptr) : QWidget(parent) {
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAttribute(Qt::WA_TranslucentBackground, true);
    setAttribute(Qt::WA_TransparentForMouseEvents, true);
  }

  void sync_state(const glass_cxx::GlassSurfaceState& next) {
    state_ = next;
    update();
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (!state_.has_effect()) return;
    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, true);
    const QRectF r = rect();
    const qreal cr = static_cast<qreal>(state_.clamped_radius(static_cast<float>(r.width()), static_cast<float>(r.height())));
    QPainterPath path;
    if (cr > 0.0) path.addRoundedRect(r, cr, cr);
    else path.addRect(r);
    if (const auto tint = state_.row.effective_tint()) {
      p.fillPath(path, QColor(tint->r(), tint->g(), tint->b(), tint->a()));
    }
    const auto optics = state_.row.optics();
    if (optics.specular > 0.01f) {
      QLinearGradient grad(r.topLeft(), r.bottomRight());
      grad.setColorAt(0.0, QColor(255, 255, 255, static_cast<int>(std::clamp(optics.specular * 185.0f, 0.0f, 240.0f))));
      grad.setColorAt(0.48, QColor(255, 255, 255, static_cast<int>(std::clamp(optics.specular * 38.0f, 0.0f, 100.0f))));
      grad.setColorAt(1.0, QColor(255, 255, 255, static_cast<int>(std::clamp(optics.specular * 120.0f, 0.0f, 200.0f))));
      const QRectF inset = r.adjusted(0.75, 0.75, -0.75, -0.75);
      QPainterPath rim_path;
      const qreal ir = std::max<qreal>(0.0, cr - 0.75);
      if (ir > 0.0) rim_path.addRoundedRect(inset, ir, ir);
      else rim_path.addRect(inset);
      p.strokePath(rim_path, QPen(QBrush(grad), 1.25));
    }
  }

 private:
  glass_cxx::GlassSurfaceState state_{};
};

class NvQtGlassWidget final : public QWidget {
 public:
  explicit NvQtGlassWidget(uint32_t id, QWidget* parent = nullptr) : QWidget(parent) {
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAttribute(Qt::WA_TranslucentBackground, true);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
    backdrop_ = new NvQtGlassBackdrop(this);
    rim_ = new NvQtGlassRimLayer(this);
    content_ = new QWidget(this);
    content_->setAttribute(Qt::WA_NoSystemBackground, true);
    content_->setAttribute(Qt::WA_TranslucentBackground, true);
    backdrop_->lower();
    rim_->stackUnder(content_);
    content_->raise();
    sync_child_geometries();
  }

  [[nodiscard]] QWidget* content_container() const noexcept { return content_; }

  void sync_state(const glass_cxx::GlassSurfaceState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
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
    rim_->sync_state(state_);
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
    if (rim_ != nullptr) rim_->setGeometry(r);
    if (content_ != nullptr) content_->setGeometry(r);
  }

  NvQtGlassBackdrop* backdrop_ = nullptr;
  NvQtGlassRimLayer* rim_ = nullptr;
  QWidget* content_ = nullptr;
  bool synced_ = false;
  glass_cxx::GlassSurfaceState state_{};
};

class QtWidgetGlassComponent final : public nv::qt::QtWidgetNativeViewComponent {
 public:
  ~QtWidgetGlassComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GLASS_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  [[nodiscard]] QWidget* child_container(QWidget* const& widget) const noexcept override {
    if (auto* gw = dynamic_cast<NvQtGlassWidget*>(widget)) return gw->content_container();
    return nullptr;
  }

  void mount_batch(nv::qt::QtWidgetSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* w = new NvQtGlassWidget(it.id);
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
      auto* gw = dynamic_cast<NvQtGlassWidget*>(raw);
      if (gw == nullptr) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = glass_cxx::GlassSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (next) gw->sync_state(*next);
    }
  }

  void unmount_batch(nv::qt::QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) widgets_.erase(it.id);
  }

  void clear() noexcept override { widgets_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtGlassWidget>> widgets_;
};

}  // namespace

std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_widget_glass_component() {
  return std::make_unique<QtWidgetGlassComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_glass_component() { return nullptr; }
#endif

}  // namespace nv::glass_qt
