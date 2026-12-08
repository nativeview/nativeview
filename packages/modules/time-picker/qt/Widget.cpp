// `nv.time_picker` Qt Widgets `NativeViewComponent` plugin (`QTimeEdit` with 12h/24h & optional
// seconds format + focusable child-deferral container).
#include <nv/time_picker/qt/component.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>

#include <QFont>
#include <QKeyEvent>
#include <QPalette>
#include <QPointer>
#include <QSignalBlocker>
#include <QString>
#include <QTime>
#include <QTimeEdit>
#include <QWidget>

#include <algorithm>
#include <array>
#include <memory>
#include <unordered_map>

namespace nv::time_picker_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::time_picker::TimePickerResolvedState;

[[nodiscard]] QTime to_qt_time(int32_t secs, const QTime& fallback) noexcept {
  const auto wt = nv::time_picker::unpack_time(secs);
  if (!wt) return fallback;
  return QTime(static_cast<int>(wt->hour), static_cast<int>(wt->minute), static_cast<int>(wt->second));
}

[[nodiscard]] QString display_format_for(const TimePickerResolvedState& s) {
  if (s.use_24h) {
    return s.include_seconds() ? QStringLiteral("HH:mm:ss") : QStringLiteral("HH:mm");
  }
  return s.include_seconds() ? QStringLiteral("h:mm:ss AP") : QStringLiteral("h:mm AP");
}

QString time_picker_style_sheet(const TimePickerResolvedState& s) {
  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  const bool dark = s.style.is_dark;
  const std::optional<host::Rgba> bg =
      s.style.visual_background.has_value()
          ? s.style.visual_background
          : (dark ? std::optional<host::Rgba>(nv::time_picker::policy_surface_color(true)) : std::nullopt);
  const std::optional<host::Rgba> fg =
      s.style.text_color.has_value()
          ? s.style.text_color
          : (dark ? std::optional<host::Rgba>(nv::time_picker::policy_text_color(true)) : std::nullopt);
  const bool has_border = s.style.has_visual_border() || s.tint.has_value() || dark;
  const std::optional<float> bw =
      s.style.has_visual_border()
          ? s.style.visual_border_width
          : (has_border ? std::optional<float>(nv::time_picker::policy_border_width_px()) : std::nullopt);
  const std::optional<host::Rgba> bc =
      s.style.has_visual_border()
          ? s.style.visual_border_color
          : (s.tint.has_value()
                 ? s.tint
                 : (dark ? std::optional<host::Rgba>(nv::time_picker::policy_border_color(true)) : std::nullopt));
  const std::optional<float> radius =
      s.style.visual_border_radius.has_value()
          ? s.style.visual_border_radius
          : (has_border ? std::optional<float>(nv::time_picker::policy_corner_radius_px()) : std::nullopt);
  const QString props = nv::qt_util::visual_qss_props(bg, fg, has_border, bw, bc, radius);
  return props.isEmpty() ? QString() : (QStringLiteral("QTimeEdit {") + props + QStringLiteral(" }"));
}

class NvTimePickerWidget;
struct TimePickerWidgetEntry;
using NvTimePickerContainer = nv::qt_util::NvFocusableDeferredContainer<TimePickerWidgetEntry>;

struct TimePickerWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvTimePickerWidget> editor;
  QPointer<NvTimePickerContainer> container;
  QFont default_font;
  QPalette default_palette;
  bool has_visual_children = false;
  bool syncing = false;
  bool synced = false;
  TimePickerResolvedState state;
};

class NvTimePickerWidget final : public nv::qt_util::NvForwardingWidget<QTimeEdit, TimePickerWidgetEntry> {
 public:
  explicit NvTimePickerWidget(TimePickerWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QTimeEdit, TimePickerWidgetEntry>(entry, parent) {
    setDisplayFormat(QStringLiteral("h:mm AP"));
    QObject::connect(this, &QTimeEdit::userTimeChanged, this,
                     [this](const QTime& time) { on_user_time_changed(time); });
  }

  void reconcile_time() {
    if (entry_ == nullptr) return;
    const auto [lo, hi] = entry_->state.normalized_bounds();
    const QTime floor_time(0, 0, 0);
    const QTime ceil_time(23, 59, 59);
    const QTime qmin = to_qt_time(lo, floor_time);
    const QTime qmax = to_qt_time(hi, ceil_time);
    const QTime eff_max = qmax < qmin ? qmin : qmax;
    const int32_t val = entry_->state.clamped_value();
    const QString fmt = display_format_for(entry_->state);

    QTime eff_min = qmin;
    QTime want = qmin;
    QString want_special;
    if (val == nv::time_picker::kTimeNone) {
      const QString ph = nv::qt::scene_string(entry_->state.placeholder);
      want_special = ph.isEmpty() ? QStringLiteral(" ") : ph;
      if (qmin > floor_time) {
        eff_min = qmin.addSecs(-1);
        sentinel_below_min_ = true;
      } else {
        eff_min = floor_time;
        sentinel_below_min_ = false;
      }
      has_none_sentinel_ = true;
      none_sentinel_ = eff_min;
      want = eff_min;
    } else {
      has_none_sentinel_ = false;
      sentinel_below_min_ = false;
      none_sentinel_ = QTime();
      want = std::clamp(to_qt_time(val, qmin), qmin, eff_max);
    }

    entry_->syncing = true;
    const QSignalBlocker blocker(this);
    if (displayFormat() != fmt) {
      setDisplayFormat(fmt);
    }
    if (specialValueText() != want_special) {
      setSpecialValueText(want_special);
    }
    if (minimumTime() != eff_min || maximumTime() != eff_max) {
      setTimeRange(eff_min, eff_max);
    }
    if (time() != want) {
      setTime(want);
    }
    entry_->syncing = false;
  }

  void stepBy(int steps) override {
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr || entry_->state.effective_disabled() ||
        steps == 0) {
      return;
    }
    const auto next = nv::time_picker::step_time_seconds(entry_->state.clamped_value(), entry_->state.min,
                                                         entry_->state.max, entry_->state.normalized_step_seconds(),
                                                         steps);
    if (next.has_value()) {
      dispatch_time_change(*next);
    }
  }

 protected:
  StepEnabled stepEnabled() const override {
    if (entry_ == nullptr || entry_->state.effective_disabled()) return StepNone;
    StepEnabled flags = StepNone;
    const int32_t cur = entry_->state.clamped_value();
    const uint32_t step_s = entry_->state.normalized_step_seconds();
    if (nv::time_picker::step_time_seconds(cur, entry_->state.min, entry_->state.max, step_s, 1).has_value()) {
      flags |= StepUpEnabled;
    }
    if (nv::time_picker::step_time_seconds(cur, entry_->state.min, entry_->state.max, step_s, -1).has_value()) {
      flags |= StepDownEnabled;
    }
    return flags;
  }

  void keyPressEvent(QKeyEvent* event) override {
    const QPointer<NvTimePickerWidget> self(this);
    bool handled = false;
    if (entry_ != nullptr && entry_->host != nullptr) {
      handled = entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
    }
    if (self.isNull()) return;
    if (handled) {
      event->accept();
      return;
    }
    if (entry_ != nullptr && !entry_->state.effective_disabled() && has_none_sentinel_ && !sentinel_below_min_ &&
        time() == none_sentinel_ && (event->key() == Qt::Key_Return || event->key() == Qt::Key_Enter)) {
      event->accept();
      dispatch_time_change(0);
      return;
    }
    QTimeEdit::keyPressEvent(event);
  }

 private:
  void dispatch_time_change(int32_t clamped) {
    const QPointer<NvTimePickerWidget> self(this);
    if (entry_ == nullptr || entry_->host == nullptr) return;
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::time_picker::encode_time_payload(clamped), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_TIME_PICKER_KEY, id, NV_TIME_PICKER_EVENT_CHANGE, words);
    if (!self.isNull() && entry_ != nullptr) reconcile_time();
  }

  void on_user_time_changed(const QTime& t) {
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr) return;
    if (entry_->state.effective_disabled() || !t.isValid()) {
      reconcile_time();
      return;
    }
    if (has_none_sentinel_ && sentinel_below_min_ && t == none_sentinel_) {
      reconcile_time();
      return;
    }
    const uint8_t sec = entry_->state.include_seconds() ? static_cast<uint8_t>(t.second()) : 0u;
    const auto packed =
        nv::time_picker::pack_time(static_cast<uint8_t>(t.hour()), static_cast<uint8_t>(t.minute()), sec);
    if (!packed) {
      reconcile_time();
      return;
    }
    const auto [lo, hi] = entry_->state.normalized_bounds();
    const int32_t clamped = nv::time_picker::clamp_time(*packed, lo, hi);
    dispatch_time_change(clamped);
  }

  bool has_none_sentinel_ = false;
  bool sentinel_below_min_ = false;
  QTime none_sentinel_;
};

class QtWidgetTimePickerComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetTimePickerComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TIME_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::time_picker::measure_time_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, QWidget* const&) const noexcept override {
    const auto it = entries_.find(node_id);
    return it != entries_.end() && it->second && !it->second->widget.isNull() && !it->second->has_visual_children &&
           !it->second->state.effective_disabled();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::time_picker::time_picker_subtag(scene, index);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<TimePickerWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvTimePickerContainer(entry.get(), nullptr);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* ed = new NvTimePickerWidget(entry.get(), nullptr);
        entry->default_font = ed->font();
        entry->default_palette = ed->palette();
        entry->editor = ed;
        entry->widget = ed;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    TimePickerResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      TimePickerWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::time_picker::resolve_time_picker_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      const QString label = nv::qt::scene_string(e.state.label);
      if (!e.has_visual_children && !e.editor.isNull()) {
        NvTimePickerWidget& ed = *e.editor;
        ed.reconcile_time();
        const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
        if (ed.layoutDirection() != want_dir) ed.setLayoutDirection(want_dir);
        if (ed.accessibleName() != label) ed.setAccessibleName(label);
        if (ed.isEnabled() != enabled) ed.setEnabled(enabled);
        if (changed) {
          nv::qt_util::apply_control_font(ed, e.default_font, e.state.style.font_family, e.state.style.font_size,
                                          e.state.style.font_weight);
          nv::qt_util::apply_accent_palette(ed, e.default_palette, e.state.tint);
          const QString css = time_picker_style_sheet(e.state);
          if (ed.styleSheet() != css) ed.setStyleSheet(css);
        }
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString val_text = nv::qt::scene_string(
            nv::time_picker::format_display_time_string(e.state.clamped_value(), e.state.use_24h, e.state.include_seconds()));
        const QString ph = nv::qt::scene_string(e.state.placeholder);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::EditableText;
          if (!a11y.has_label) s.label = label;
          s.value_text = val_text;
          s.placeholder = ph;
          s.focusable = enabled;
          s.disabled = !enabled;
        });
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  bool focus(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget == nullptr) return false;
    widget->setFocus(Qt::OtherFocusReason);
    return true;
  }

  void blur(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget != nullptr && widget->hasFocus()) widget->clearFocus();
  }

  void clear() noexcept override {
    for (auto& [id, e] : entries_) {
      nv::qt_util::detach_dual_widget_entry<TimePickerWidgetEntry, &TimePickerWidgetEntry::editor,
                                            &TimePickerWidgetEntry::container>(e.get());
    }
    entries_.clear();
  }

 private:
  void teardown_entry(uint32_t id) {
    nv::qt_util::teardown_widget_entry(entries_, id,
                                       &nv::qt_util::detach_dual_widget_entry<TimePickerWidgetEntry,
                                                                              &TimePickerWidgetEntry::editor,
                                                                              &TimePickerWidgetEntry::container>);
  }

  std::unordered_map<uint32_t, std::unique_ptr<TimePickerWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_time_picker_component() {
  return std::make_unique<QtWidgetTimePickerComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_time_picker_component() { return nullptr; }
#endif

}  // namespace nv::time_picker_qt
