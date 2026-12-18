// Qt 6 Quick `nv.glass` component (`QQuickPaintedItem`) rendering translucent frosted glass +
// tint + dual-angle specular rim highlight.
#include <nv/glass/qt/component.hpp>
#include <nv/glass/spec.hpp>

#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <algorithm>
#include <unordered_map>

namespace nv::glass_qt {

namespace {

class NvQtQuickGlassItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickGlassItem(QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    setOpaquePainting(false);
  }

  void sync_state(const glass_cxx::GlassSurfaceState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setOpacity(static_cast<qreal>(state_.opacity));
    update();
  }

  void paint(QPainter* painter) override {
    if (painter == nullptr || !state_.has_effect()) return;
    painter->setRenderHint(QPainter::Antialiasing, true);
    const QRectF r = boundingRect();
    const qreal cr = static_cast<qreal>(state_.clamped_radius(static_cast<float>(r.width()), static_cast<float>(r.height())));
    QPainterPath path;
    if (cr > 0.0) path.addRoundedRect(r, cr, cr);
    else path.addRect(r);
    const auto optics = state_.row.optics();
    const int wash_a = static_cast<int>(std::clamp((optics.base_tint_alpha + 0.12f) * 255.0f, 14.0f, 150.0f));
    painter->fillPath(path, QColor(246, 249, 255, wash_a));
    if (const auto tint = state_.row.effective_tint()) {
      painter->fillPath(path, QColor(tint->r(), tint->g(), tint->b(), tint->a()));
    }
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
      painter->strokePath(rim_path, QPen(QBrush(grad), 1.25));
    }
  }

 private:
  bool synced_ = false;
  glass_cxx::GlassSurfaceState state_{};
};

class QtQuickGlassComponent final : public nv::qt::QtQuickNativeViewComponent {
 public:
  ~QtQuickGlassComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_GLASS_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  void mount_batch(nv::qt::QtQuickSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickGlassItem();
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(nv::qt::QtQuickSyncContext&, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);
    for (const auto& it : items) {
      QQuickItem* raw = it.handle != nullptr ? *it.handle : nullptr;
      auto* gi = dynamic_cast<NvQtQuickGlassItem*>(raw);
      if (gi == nullptr) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = glass_cxx::GlassSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (next) gi->sync_state(*next);
    }
  }

  void unmount_batch(nv::qt::QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) items_.erase(it.id);
  }

  void clear() noexcept override { items_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtQuickGlassItem>> items_;
};

}  // namespace

std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_glass_component() {
  return std::make_unique<QtQuickGlassComponent>();
}

}  // namespace nv::glass_qt
