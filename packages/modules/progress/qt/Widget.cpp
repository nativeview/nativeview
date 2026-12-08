// `nv.progress` Qt Widgets `NativeViewComponent` plugin (`QProgressBar` + child-deferral container).
#include <nv/progress/qt/component.hpp>

#include <nv/progress/nv_progress_tables.generated.h>
#include <nv/progress/state.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QPointer>
#include <QProgressBar>
#include <QString>
#include <QTimer>
#include <QWidget>

#include <cmath>
#include <memory>
#include <unordered_map>
#include <utility>

namespace nv::progress_qt {

namespace {

using nv::progress::ProgressResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::qt_util::qss_px;
using nv::qt_util::qss_rgba;

QString progress_style_sheet(const ProgressResolvedState& s) {
  QString css;
  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  QString bar;
  if (s.visual_background.has_value()) {
    bar += QStringLiteral(" background-color: %1;").arg(qss_rgba(*s.visual_background));
  }
  if (s.has_visual_border()) {
    bar += QStringLiteral(" border: %1px solid %2;")
               .arg(qss_px(*s.visual_border_width))
               .arg(qss_rgba(*s.visual_border_color));
  }
  if (s.visual_border_radius.has_value()) {
    bar += QStringLiteral(" border-radius: %1px;").arg(qss_px(*s.visual_border_radius));
  }
  if (!bar.isEmpty()) {
    css += QStringLiteral("QProgressBar {") + bar + QStringLiteral(" }");
  }
  if (s.entry.tint.has_value()) {
    QString chunk = QStringLiteral(" background-color: %1;").arg(qss_rgba(*s.entry.tint));
    if (s.visual_border_radius.has_value()) {
      chunk += QStringLiteral(" border-radius: %1px;").arg(qss_px(*s.visual_border_radius));
    }
    css += QStringLiteral(" QProgressBar::chunk {") + chunk + QStringLiteral(" }");
  }
  return css;
}

struct ProgressWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<QProgressBar> bar;
  bool has_visual_children = false;
  bool has_explicit_role = false;
  bool synced = false;
  std::optional<float> last_frac;
  ProgressResolvedState state;
};

class QtWidgetProgressComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetProgressComponent() override { clear(); }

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

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<ProgressWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new QWidget(nullptr);
        container->setAttribute(Qt::WA_NoSystemBackground, true);
        container->setAutoFillBackground(false);
        entry->widget = container;
      } else {
        auto* bar = new QProgressBar(nullptr);
        bar->setTextVisible(false);
        bar->setRange(0, 1000);
        bar->setValue(0);
        entry->bar = bar;
        entry->widget = bar;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) entries_.erase(id);

    const int64_t now_s = host::current_epoch_seconds();
    ProgressResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      ProgressWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::progress::resolve_progress_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      const std::optional<float> frac = e.state.fraction_at(now_s);
      e.last_frac = frac;
      if (!e.has_visual_children && !e.bar.isNull()) {
        QProgressBar& bar = *e.bar;
        if (frac.has_value()) {
          if (bar.minimum() != 0 || bar.maximum() != 1000) bar.setRange(0, 1000);
          const int step = e.state.step_1000_at(now_s);
          if (bar.value() != step) bar.setValue(step);
        } else {
          if (bar.minimum() != 0 || bar.maximum() != 0) bar.setRange(0, 0);
        }
        if (changed) {
          const QString css = progress_style_sheet(e.state);
          if (bar.styleSheet() != css) bar.setStyleSheet(css);
        }
      }

      if (ctx.host != nullptr) {
        e.has_explicit_role = nv::qt_util::read_explicit_a11y(scene, tables, it.index).has_role;
        nv::qt_util::push_progress_semantics(e.host, e.id, e.has_explicit_role, frac);
      }
    }
    update_live_timer(now_s);
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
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
      if (e && !e->has_visual_children && !e->bar.isNull() && e->state.is_timer_active_at(now_s)) {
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
            if (!e || e->has_visual_children || e->bar.isNull() || !e->state.has_timer_interval()) continue;
            const std::optional<float> frac = e->state.fraction_at(tick_s);
            const int step = e->state.step_1000_at(tick_s);
            if (e->bar->value() != step) e->bar->setValue(step);
            if (frac.has_value() && (!e->last_frac.has_value() || *e->last_frac != *frac)) {
              e->last_frac = frac;
              nv::qt_util::push_progress_semantics(e->host, e->id, e->has_explicit_role, frac);
            }
            if (e->state.is_timer_active_at(tick_s)) keep = true;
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
  std::unordered_map<uint32_t, std::unique_ptr<ProgressWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_progress_component() {
  return std::make_unique<QtWidgetProgressComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_progress_component() { return nullptr; }
#endif

}  // namespace nv::progress_qt
