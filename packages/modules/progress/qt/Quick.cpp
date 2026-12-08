// `nv.progress` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem` using `nv::progress::paint_state`).
#include <nv/progress/qt/component.hpp>

#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/state.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QColor>
#include <QPainter>
#include <QPainterPath>
#include <QPointer>
#include <QQuickPaintedItem>
#include <QTimer>

#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::progress_qt {

namespace {

using nv::progress::ProgressResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

class NvQtQuickProgressItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickProgressItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    // Parent `NvQtQuickItem` owns unified pointer picking and keyboard pipeline.
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const ProgressResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvProgressIndeterminate", state_.indeterminate());
    update();
  }

  [[nodiscard]] bool has_timer_interval() const noexcept {
    return synced_ && !state_.defer_to_children() && state_.has_timer_interval();
  }

  [[nodiscard]] bool is_timer_active_at(int64_t now_s) const noexcept {
    return synced_ && !state_.defer_to_children() && state_.is_timer_active_at(now_s);
  }

  [[nodiscard]] std::optional<float> fraction_at(int64_t now_s) const noexcept {
    return synced_ ? state_.fraction_at(now_s) : std::nullopt;
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const float w = static_cast<float>(box.width());
    const float h = static_cast<float>(box.height());
    const auto geom = nv::progress::compute_geometry(state_.entry, w, h, host::current_epoch_seconds());
    if (!geom) return;

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`.
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);
    p->setClipRect(box, Qt::IntersectClip);
    p->translate(box.topLeft());

    QPainterPath track;
    track.addRoundedRect(QRectF(0.0, geom->bar_y, w, geom->bar_h), geom->radius, geom->radius);
    p->fillPath(track, QColor(geom->track.r(), geom->track.g(), geom->track.b(), geom->track.a()));

    if (geom->has_segment && geom->seg_w > 0.0f) {
      p->setClipPath(track, Qt::IntersectClip);
      QPainterPath seg;
      seg.addRoundedRect(QRectF(geom->seg_x, geom->bar_y, geom->seg_w, geom->bar_h), geom->radius, geom->radius);
      p->fillPath(seg, QColor(geom->fg.r(), geom->fg.g(), geom->fg.b(), geom->fg.a()));
    }

    p->restore();
  }

 private:
  bool synced_ = false;
  ProgressResolvedState state_;
};

class QtQuickProgressComponent final : public QtQuickNativeViewComponent {
 public:
  struct QuickEntry {
    QtHost* host = nullptr;
    uint32_t id = 0u;
    bool has_explicit_role = false;
    std::optional<float> last_frac;
    QPointer<NvQtQuickProgressItem> item;
  };

  ~QtQuickProgressComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PROGRESS_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::progress::measure_progress_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::progress::progress_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickProgressItem(it.id, ctx.root_item);
      entries_[it.id] = QuickEntry{ctx.host, it.id, false, std::nullopt, item};
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) entries_.erase(id);

    const int64_t now_s = host::current_epoch_seconds();
    ProgressResolvedState next;
    for (const auto& it : items) {
      const auto iit = entries_.find(it.id);
      if (iit == entries_.end() || iit->second.item.isNull()) continue;
      QuickEntry& e = iit->second;
      e.host = ctx.host;
      if (!nv::progress::resolve_progress_state(scene, tables, table, it.index, next)) continue;
      e.item->sync_state(next);

      const std::optional<float> frac = next.fraction_at(now_s);
      e.last_frac = frac;
      if (ctx.host != nullptr) {
        e.has_explicit_role = nv::qt_util::read_explicit_a11y(scene, tables, it.index).has_role;
        nv::qt_util::push_progress_semantics(e.host, e.id, e.has_explicit_role, frac);
      }
    }
    update_live_timer(now_s);
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) entries_.erase(it.id);
    update_live_timer(host::current_epoch_seconds());
  }

  void clear() noexcept override {
    if (timer_) timer_->stop();
    entries_.clear();
  }

 private:
  void update_live_timer(int64_t now_s) {
    bool any = false;
    for (const auto& [_, e] : entries_) {
      if (!e.item.isNull() && e.item->is_timer_active_at(now_s)) {
        any = true;
        break;
      }
    }
    if (any) {
      if (!timer_) {
        timer_ = std::make_unique<QTimer>();
        timer_->setInterval(1000);
        QObject::connect(timer_.get(), &QTimer::timeout, [this] {
          const int64_t tick_s = host::current_epoch_seconds();
          bool keep = false;
          for (auto& [_, e] : entries_) {
            if (e.item.isNull() || !e.item->has_timer_interval()) continue;
            e.item->update();
            const std::optional<float> frac = e.item->fraction_at(tick_s);
            if (frac.has_value() && (!e.last_frac.has_value() || *e.last_frac != *frac)) {
              e.last_frac = frac;
              nv::qt_util::push_progress_semantics(e.host, e.id, e.has_explicit_role, frac);
            }
            if (e.item->is_timer_active_at(tick_s)) keep = true;
          }
          if (!keep && timer_) timer_->stop();
        });
      }
      if (!timer_->isActive()) timer_->start();
    } else if (timer_ && timer_->isActive()) {
      timer_->stop();
    }
  }

  std::unique_ptr<QTimer> timer_;
  std::unordered_map<uint32_t, QuickEntry> entries_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_progress_component() {
  return std::make_unique<QtQuickProgressComponent>();
}

}  // namespace nv::progress_qt
