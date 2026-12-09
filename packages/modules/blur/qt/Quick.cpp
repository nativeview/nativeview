// `nv.blur_surface` Qt Quick `NativeViewComponent` (`QQuickPaintedItem`) rendering a clipped
// rounded / G2 continuous-squircle translucent frosted-surface fallback + optional tint overlay.
// `QQuickPaintedItem` cannot sample arbitrary behind-scene framebuffer pixels without a scene-graph
// shader effect source, so this leaf paints the resolved material frost and tint directly via
// `QPainter` with zero per-frame offscreen image allocations.
#include <nv/blur/qt/component.hpp>
#include <nv/blur/spec.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/paint_helpers.hpp>

#include <QColor>
#include <QPainter>
#include <QPainterPath>
#include <QPointer>
#include <QQuickPaintedItem>
#include <QRectF>
#include <QVariant>

#include <cmath>
#include <cstdint>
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

class NvQtQuickBlurItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickBlurItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const blur_cxx::BlurSurfaceState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvBlurRadius", QVariant::fromValue<double>(static_cast<double>(state_.blur_radius_px())));
    setProperty("nvBlurMaterial", QVariant::fromValue<int>(static_cast<int>(state_.row.material)));
    setProperty("nvBlurIntensity", QVariant::fromValue<double>(static_cast<double>(state_.row.intensity)));
    setProperty("nvBlurHasTint", QVariant::fromValue<bool>(state_.effective_tint().has_value()));
    // Apply node opacity once on the `QQuickItem` (idempotent with `NvQtQuickItem::sync_node_chrome`).
    setOpacity(static_cast<qreal>(state_.opacity));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || !state_.has_effect()) return;
    const QRectF box = boundingRect();
    const qreal w = box.width();
    const qreal h = box.height();
    if (!(w > 0.0 && h > 0.0)) return;

    const float blur_px = state_.blur_radius_px();
    const auto tint = state_.effective_tint();
    if (blur_px <= 0.0f && !tint.has_value()) return;

    const QPainterPath clip = build_clip_path(box, state_.border_radius, state_.corner_curve);
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);
    p->setPen(Qt::NoPen);

    // Direct clipped frosted-surface fallback: paint the resolved material frost plate without
    // allocating a per-frame offscreen `QImage` or CPU blur buffer.
    if (blur_px > 0.0f) {
      const host::Rgba frost = blur_cxx::material_frost_tint(state_.row.material, state_.row.intensity);
      if (frost.a() > 0u) {
        p->fillPath(clip, to_qcolor(frost));
      }
    }

    if (tint.has_value()) {
      p->fillPath(clip, to_qcolor(*tint));
    }

    p->restore();
  }

 private:
  bool synced_ = false;
  blur_cxx::BlurSurfaceState state_{};
};

class QtQuickBlurComponent final : public nv::qt::QtQuickNativeViewComponent {
 public:
  ~QtQuickBlurComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BLUR_SURFACE_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  void mount_batch(nv::qt::QtQuickSyncContext&, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickBlurItem(it.id);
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
      auto* blur_item = dynamic_cast<NvQtQuickBlurItem*>(raw);
      if (blur_item == nullptr) continue;
      const auto row_idx = table.row_of_node(it.index);
      if (!row_idx) continue;
      const auto next = blur_cxx::BlurSurfaceState::read_node(scene, tables, table, it.index, *row_idx);
      if (!next) continue;
      blur_item->sync_state(*next);
    }
  }

  void unmount_batch(nv::qt::QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) items_.erase(it.id);
  }

  void clear() noexcept override { items_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtQuickBlurItem>> items_;
};

}  // namespace

std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_blur_component() {
  return std::make_unique<QtQuickBlurComponent>();
}

}  // namespace nv::blur_qt
