// `nv.date_picker` Qt Widgets `NativeViewComponent` plugin (`QDateEdit` with calendar popup +
// focusable child-deferral container).
#include <nv/date_picker/qt/component.hpp>

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QCalendarWidget>
#include <QDate>
#include <QDateEdit>
#include <QFont>
#include <QPalette>
#include <QPointer>
#include <QSignalBlocker>
#include <QString>
#include <QWidget>

#include <algorithm>
#include <array>
#include <memory>
#include <unordered_map>

namespace nv::date_picker_qt {

namespace {

using nv::date_picker::DatePickerResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;

[[nodiscard]] QDate to_qt_date(int32_t packed, const QDate& fallback) {
  const auto civil = nv::date_picker::unpack_date(packed);
  if (!civil) return fallback;
  // `QDateTimeEdit` bounds years to `[100, 9999]`; clamp monotonically against the floor/ceiling
  // so pre-floor bounds (`min <= max`) never invert.
  if (civil->year < 100) return QDate(100, 1, 1);
  if (civil->year > 9999) return QDate(9999, 12, 31);
  const QDate qd(civil->year, static_cast<int>(civil->month), static_cast<int>(civil->day));
  return qd.isValid() ? qd : fallback;
}

QString date_picker_style_sheet(const DatePickerResolvedState& s) {
  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  const QString props = nv::qt_util::visual_qss_props(s.style.visual_background, s.style.text_color,
                                                      s.style.has_visual_border(), s.style.visual_border_width,
                                                      s.style.visual_border_color, s.style.visual_border_radius);
  return props.isEmpty() ? QString() : (QStringLiteral("QDateEdit {") + props + QStringLiteral(" }"));
}

class NvDatePickerWidget;
struct DatePickerWidgetEntry;
using NvDatePickerContainer = nv::qt_util::NvFocusableDeferredContainer<DatePickerWidgetEntry>;

struct DatePickerWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvDatePickerWidget> editor;
  QPointer<NvDatePickerContainer> container;
  QFont default_font;
  QPalette default_palette;
  bool has_visual_children = false;
  bool syncing = false;
  bool synced = false;
  DatePickerResolvedState state;
};

class NvDatePickerWidget final : public nv::qt_util::NvForwardingWidget<QDateEdit, DatePickerWidgetEntry> {
 public:
  explicit NvDatePickerWidget(DatePickerWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QDateEdit, DatePickerWidgetEntry>(entry, parent) {
    setCalendarPopup(true);
    setDisplayFormat(QStringLiteral("yyyy-MM-dd"));
    QObject::connect(this, &QDateEdit::userDateChanged, this,
                     [this](const QDate& date) { on_user_date_changed(date); });
    if (QCalendarWidget* cal = calendarWidget()) {
      QObject::connect(cal, &QCalendarWidget::clicked, this,
                       [this](const QDate& date) { on_calendar_clicked(date); });
    }
  }

  void reconcile_date() {
    if (entry_ == nullptr) return;
    const auto [lo, hi] = entry_->state.normalized_bounds();
    const QDate floor_date(100, 1, 1);
    const QDate qmin = to_qt_date(lo, floor_date);
    const QDate qmax = to_qt_date(hi, QDate(9999, 12, 31));
    const QDate eff_max = qmax < qmin ? qmin : qmax;
    const int32_t val = entry_->state.clamped_value();

    QDate eff_min = qmin;
    QDate want = qmin;
    QString want_special;
    if (val == nv::date_picker::kDateNone) {
      const QString ph = nv::qt::scene_string(entry_->state.placeholder);
      want_special = ph.isEmpty() ? QStringLiteral(" ") : ph;
      if (qmin > floor_date) {
        eff_min = qmin.addDays(-1);
        sentinel_below_min_ = true;
      } else {
        eff_min = floor_date;
        sentinel_below_min_ = false;
      }
      has_none_sentinel_ = true;
      none_sentinel_ = eff_min;
      want = eff_min;
    } else {
      has_none_sentinel_ = false;
      sentinel_below_min_ = false;
      none_sentinel_ = QDate();
      want = std::clamp(to_qt_date(val, qmin), qmin, eff_max);
    }

    entry_->syncing = true;
    const QSignalBlocker blocker(this);
    if (specialValueText() != want_special) {
      setSpecialValueText(want_special);
    }
    if (minimumDate() != eff_min || maximumDate() != eff_max) {
      setDateRange(eff_min, eff_max);
    }
    if (date() != want) {
      setDate(want);
    }
    entry_->syncing = false;
  }

 private:
  void dispatch_picked_date(const QDate& d) {
    const QPointer<NvDatePickerWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr) return;
    if (entry_->state.effective_disabled() || !d.isValid()) {
      reconcile_date();
      return;
    }
    const auto packed = nv::date_picker::pack_date(d.year(), static_cast<uint8_t>(d.month()),
                                                   static_cast<uint8_t>(d.day()));
    if (!packed) {
      reconcile_date();
      return;
    }
    const auto [lo, hi] = entry_->state.normalized_bounds();
    const int32_t clamped = nv::date_picker::clamp_date(*packed, lo, hi);
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::date_picker::encode_date_payload(clamped), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_DATE_PICKER_KEY, id, NV_DATE_PICKER_EVENT_CHANGE, words);
    if (!self.isNull() && entry_ != nullptr) reconcile_date();
  }

  void on_user_date_changed(const QDate& d) {
    if (entry_ == nullptr || entry_->syncing) return;
    if (has_none_sentinel_ && sentinel_below_min_ && d == none_sentinel_) {
      reconcile_date();
      return;
    }
    dispatch_picked_date(d);
  }

  void on_calendar_clicked(const QDate& d) {
    // When `value == kDateNone` and `qmin == QDate(100, 1, 1)`, clicking `none_sentinel_` does not
    // change `QDateEdit::date()` so `userDateChanged` will not fire; dispatch directly.
    if (has_none_sentinel_ && !sentinel_below_min_ && d == none_sentinel_) {
      dispatch_picked_date(d);
    }
  }

  bool has_none_sentinel_ = false;
  bool sentinel_below_min_ = false;
  QDate none_sentinel_;
};

class QtWidgetDatePickerComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetDatePickerComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_DATE_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::date_picker::measure_date_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::date_picker::date_picker_subtag(scene, index);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<DatePickerWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvDatePickerContainer(entry.get(), nullptr);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* ed = new NvDatePickerWidget(entry.get(), nullptr);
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

    DatePickerResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      DatePickerWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::date_picker::resolve_date_picker_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      if (!e.has_visual_children && !e.editor.isNull()) {
        NvDatePickerWidget& ed = *e.editor;
        ed.reconcile_date();
        const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
        if (ed.layoutDirection() != want_dir) ed.setLayoutDirection(want_dir);
        // Always enforce enabled state outside `if (changed)` so `WidgetReconciler::apply_semantics`
        // cannot overwrite `DatePicker::disabled` when only `Accessibility` mutates.
        if (ed.isEnabled() != enabled) ed.setEnabled(enabled);
        if (changed) {
          nv::qt_util::apply_control_font(ed, e.default_font, e.state.style.font_family, e.state.style.font_size,
                                          e.state.style.font_weight);
          nv::qt_util::apply_accent_palette(ed, e.default_palette, e.state.tint);
          const QString css = date_picker_style_sheet(e.state);
          if (ed.styleSheet() != css) ed.setStyleSheet(css);
        }
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        const QString val_text = nv::qt::scene_string(nv::date_picker::format_iso_date_string(e.state.clamped_value()));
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
      nv::qt_util::detach_dual_widget_entry<DatePickerWidgetEntry, &DatePickerWidgetEntry::editor,
                                            &DatePickerWidgetEntry::container>(e.get());
    }
    entries_.clear();
  }

 private:
  void teardown_entry(uint32_t id) {
    nv::qt_util::teardown_widget_entry(entries_, id,
                                       &nv::qt_util::detach_dual_widget_entry<DatePickerWidgetEntry,
                                                                              &DatePickerWidgetEntry::editor,
                                                                              &DatePickerWidgetEntry::container>);
  }

  std::unordered_map<uint32_t, std::unique_ptr<DatePickerWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_date_picker_component() {
  return std::make_unique<QtWidgetDatePickerComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_date_picker_component() { return nullptr; }
#endif

}  // namespace nv::date_picker_qt
