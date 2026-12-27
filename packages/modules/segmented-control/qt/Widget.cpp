// `nv.segmented_control` Qt Widgets `NativeViewComponent` plugin (`QHBoxLayout` + `QButtonGroup` +
// checkable `QPushButton`s, plus focusable child-deferral container).
#include <nv/segmented_control/qt/component.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>

#include <QApplication>
#include <QThread>
#include <QButtonGroup>
#include <QFont>
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QPalette>
#include <QPointer>
#include <QPushButton>
#include <QSignalBlocker>
#include <QString>
#include <QWidget>

#include <algorithm>
#include <array>
#include <memory>
#include <unordered_map>
#include <vector>

namespace nv::segmented_control_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::segmented_control::SegmentedControlResolvedState;
using nv::segmented_control::SegmentNavKey;

constexpr float kTrackBorder = 1.0f;

QString segmented_style_sheet(const SegmentedControlResolvedState& s) {
  const bool dark = s.style.is_dark;
  const host::Rgba track = s.style.visual_background.value_or(nv::segmented_control::policy_track_color(dark));
  const host::Rgba border =
      s.style.has_visual_border() ? *s.style.visual_border_color : nv::segmented_control::policy_border_color(dark);
  const float bw = s.style.has_visual_border() ? *s.style.visual_border_width : kTrackBorder;
  const float outer_r = s.style.visual_border_radius.value_or(nv::segmented_control::policy_outer_radius_px());
  const float pill_r =
      (s.style.visual_border_radius.has_value() && *s.style.visual_border_radius <= 0.0f)
          ? 0.0f
          : nv::segmented_control::policy_pill_radius_px();
  const host::Rgba pill = s.tint.value_or(nv::segmented_control::policy_pill_color(dark));
  const host::Rgba base_fg = s.style.text_color.value_or(nv::segmented_control::policy_text_color(dark));
  const host::Rgba active_fg = s.tint.has_value() ? nv::segmented_control::contrasting_text_on(*s.tint) : base_fg;

  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  return QStringLiteral(
             "QWidget#nvSegRoot { background-color: %1; border: %2px solid %3; border-radius: %4px; }"
             "QWidget#nvSegRoot QPushButton { background-color: transparent; border: none; border-radius: %5px; "
             "color: %6; padding: 0px %7px; }"
             "QWidget#nvSegRoot QPushButton:checked { background-color: %8; color: %9; font-weight: 600; }"
             "QWidget#nvSegRoot QPushButton:disabled { color: %10; }")
      .arg(nv::qt_util::qss_rgba(track))
      .arg(nv::qt_util::qss_px(bw))
      .arg(nv::qt_util::qss_rgba(border))
      .arg(nv::qt_util::qss_px(outer_r))
      .arg(nv::qt_util::qss_px(pill_r))
      .arg(nv::qt_util::qss_rgba(base_fg))
      .arg(nv::qt_util::qss_px(nv::segmented_control::policy_segment_padding_x_px()))
      .arg(nv::qt_util::qss_rgba(pill))
      .arg(nv::qt_util::qss_rgba(active_fg))
      .arg(nv::qt_util::qss_rgba(host::scale_rgba_alpha(base_fg, 0.45f)));
}

class NvSegmentedControlWidget;
struct SegmentedWidgetEntry;
using NvSegmentedContainer = nv::qt_util::NvFocusableDeferredContainer<SegmentedWidgetEntry>;

struct SegmentedWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvSegmentedControlWidget> control;
  QPointer<NvSegmentedContainer> container;
  QFont default_font;
  QPalette default_palette;
  bool has_visual_children = false;
  bool syncing = false;
  bool synced = false;
  SegmentedControlResolvedState state;
};

class NvSegmentButton final : public QPushButton {
 public:
  NvSegmentButton(SegmentedWidgetEntry* entry, NvSegmentedControlWidget* owner, size_t seg_idx,
                  QWidget* parent = nullptr)
      : QPushButton(parent), entry_(entry), owner_(owner), seg_idx_(seg_idx) {
    setCheckable(true);
    setFlat(true);
    setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
    setProperty("nvSegIdx", static_cast<int>(seg_idx));
  }

  void detach() noexcept {
    entry_ = nullptr;
    owner_ = nullptr;
  }

 protected:
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override {
    const QPointer<NvSegmentButton> self(this);
    QPushButton::focusInEvent(event);
    if (!self.isNull() && entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_focus(entry_->id, true);
    }
  }
  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvSegmentButton> self(this);
    QPushButton::focusOutEvent(event);
    if (!self.isNull() && entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_focus(entry_->id, false);
    }
  }

 private:
  SegmentedWidgetEntry* entry_ = nullptr;
  NvSegmentedControlWidget* owner_ = nullptr;
  size_t seg_idx_ = 0u;
};

class NvSegmentedControlWidget final : public nv::qt_util::NvForwardingWidget<QWidget, SegmentedWidgetEntry> {
 public:
  explicit NvSegmentedControlWidget(SegmentedWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QWidget, SegmentedWidgetEntry>(entry, parent),
        layout_(new QHBoxLayout(this)),
        group_(new QButtonGroup(this)) {
    setObjectName(QStringLiteral("nvSegRoot"));
    setAttribute(Qt::WA_StyledBackground, true);
    const int inset = static_cast<int>(nv::segmented_control::policy_inner_inset_px());
    layout_->setContentsMargins(inset, inset, inset, inset);
    layout_->setSpacing(0);
    group_->setExclusive(true);
    QObject::connect(group_, &QButtonGroup::idClicked, this, [this](int id) { on_segment_clicked(id); });
  }

  void detach_all() noexcept {
    for (auto& b : buttons_) {
      if (!b.isNull()) b->detach();
    }
    detach();
  }

  void sync_segments(const QFont& base_font) {
    if (entry_ == nullptr) return;
    const size_t count = std::min(entry_->state.options.size(), nv::segmented_control::kMaxSegments);
    entry_->syncing = true;
    const QSignalBlocker group_blocker(group_);

    if (buttons_.size() != count) {
      for (auto& b : buttons_) {
        if (!b.isNull()) {
          NvSegmentButton* btn = b.data();
          group_->removeButton(btn);
          layout_->removeWidget(btn);
          btn->detach();
          btn->hide();
          btn->setParent(nullptr);
          btn->deleteLater();
        }
      }
      buttons_.clear();
      buttons_.reserve(count);
      for (size_t i = 0u; i < count; ++i) {
        auto* btn = new NvSegmentButton(entry_, this, i, this);
        group_->addButton(btn, static_cast<int>(i));
        layout_->addWidget(btn, 1);
        buttons_.push_back(btn);
      }
    }

    const bool parent_enabled = !entry_->state.effective_disabled();
    for (size_t i = 0u; i < count; ++i) {
      if (buttons_[i].isNull()) continue;
      NvSegmentButton& btn = *buttons_[i];
      const QSignalBlocker btn_blocker(&btn);
      const QString lbl = nv::qt::scene_string(entry_->state.options[i].label);
      if (btn.text() != lbl) btn.setText(lbl);
      const bool seg_en = parent_enabled && !entry_->state.options[i].disabled;
      if (btn.isEnabled() != seg_en) btn.setEnabled(seg_en);
      nv::qt_util::apply_control_font(btn, base_font, entry_->state.style.font_family, entry_->state.style.font_size,
                                      entry_->state.style.font_weight);
    }
    entry_->syncing = false;
    reconcile_selection();
  }

  void reconcile_selection() {
    if (entry_ == nullptr) return;
    const auto valid = entry_->state.valid_selected_index();
    entry_->syncing = true;
    const QSignalBlocker group_blocker(group_);
    if (!valid.has_value()) {
      group_->setExclusive(false);
      for (auto& b : buttons_) {
        if (!b.isNull() && b->isChecked()) {
          const QSignalBlocker bb(b.data());
          b->setChecked(false);
        }
      }
      group_->setExclusive(true);
    } else {
      group_->setExclusive(true);
      for (size_t i = 0u; i < buttons_.size(); ++i) {
        if (buttons_[i].isNull()) continue;
        const bool want = (i == *valid);
        if (buttons_[i]->isChecked() != want) {
          const QSignalBlocker bb(buttons_[i].data());
          buttons_[i]->setChecked(want);
        }
      }
    }
    entry_->syncing = false;
  }

  void dispatch_segment_index(size_t idx) {
    const QPointer<NvSegmentedControlWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr) return;
    if (entry_->state.effective_disabled() || idx >= entry_->state.options.size() ||
        entry_->state.is_option_disabled(idx) || entry_->state.valid_selected_index() == idx) {
      reconcile_selection();
      return;
    }
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::segmented_control::encode_segment_index(idx), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SEGMENTED_CONTROL_KEY, id, NV_SEGMENTED_CONTROL_EVENT_CHANGE, words);
    if (!self.isNull() && entry_ != nullptr) reconcile_selection();
  }

  void focus_segment(size_t idx) {
    if (idx < buttons_.size() && !buttons_[idx].isNull() && buttons_[idx]->isEnabled()) {
      buttons_[idx]->setFocus(Qt::OtherFocusReason);
    }
  }

  void focus_preferred_segment() {
    if (entry_ != nullptr) {
      if (const auto sel = entry_->state.valid_selected_index(); sel.has_value() && *sel < buttons_.size()) {
        if (!buttons_[*sel].isNull() && buttons_[*sel]->isEnabled()) {
          buttons_[*sel]->setFocus(Qt::OtherFocusReason);
          return;
        }
      }
    }
    for (auto& b : buttons_) {
      if (!b.isNull() && b->isEnabled()) {
        b->setFocus(Qt::OtherFocusReason);
        return;
      }
    }
    setFocus(Qt::OtherFocusReason);
  }

 private:
  void on_segment_clicked(int idx) {
    if (idx < 0) {
      reconcile_selection();
      return;
    }
    dispatch_segment_index(static_cast<size_t>(idx));
  }

  QHBoxLayout* layout_ = nullptr;
  QButtonGroup* group_ = nullptr;
  std::vector<QPointer<NvSegmentButton>> buttons_;
};

void NvSegmentButton::keyPressEvent(QKeyEvent* event) {
  const QPointer<NvSegmentButton> self(this);
  bool handled = false;
  if (entry_ != nullptr && entry_->host != nullptr) {
    handled = entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
  }
  if (self.isNull() || entry_ == nullptr) return;
  if (handled) {
    event->accept();
    return;
  }
  std::optional<SegmentNavKey> nav;
  switch (event->key()) {
    case Qt::Key_Left: nav = SegmentNavKey::ArrowLeft; break;
    case Qt::Key_Right: nav = SegmentNavKey::ArrowRight; break;
    case Qt::Key_Home: nav = SegmentNavKey::Home; break;
    case Qt::Key_End: nav = SegmentNavKey::End; break;
    default: break;
  }
  if (nav.has_value() && owner_ != nullptr && !entry_->state.effective_disabled()) {
    const auto next = nv::segmented_control::resolve_segment_nav(
        *nav, seg_idx_, entry_->state.disabled_mask(), entry_->state.options.size(), entry_->state.rtl);
    if (next.has_value()) {
      event->accept();
      const QPointer<NvSegmentedControlWidget> owner(owner_);
      owner->dispatch_segment_index(*next);
      if (!owner.isNull()) owner->focus_segment(*next);
      return;
    }
  }
  QPushButton::keyPressEvent(event);
}

void NvSegmentButton::keyReleaseEvent(QKeyEvent* event) {
  const QPointer<NvSegmentButton> self(this);
  if (entry_ != nullptr && entry_->host != nullptr) {
    entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_UP, *event, false);
  }
  if (self.isNull()) return;
  QPushButton::keyReleaseEvent(event);
}

class QtWidgetSegmentedControlComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetSegmentedControlComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SEGMENTED_CONTROL_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::segmented_control::measure_native_segmented_control_leaf(
        input, native_h_, [&](float& w, float& h) { return probe_native_segments(input, w, h); }, out_w, out_h);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, QWidget* const&) const noexcept override {
    return nv::qt_util::pointer_owner(entries_, node_id) != nullptr;
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::segmented_control::segmented_control_subtag(scene, index);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    options_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                                 full);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<SegmentedWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvSegmentedContainer(entry.get(), nullptr);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* ctrl = new NvSegmentedControlWidget(entry.get(), nullptr);
        entry->default_font = ctrl->font();
        entry->default_palette = ctrl->palette();
        entry->control = ctrl;
        entry->widget = ctrl;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) {
      options_cache_.erase(id);
      teardown_entry(id);
    }

    SegmentedControlResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      SegmentedWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::segmented_control::resolve_segmented_control_state(scene, tables, table, it.index,
                                                                  options_cache_.find(it.id), next)) {
        continue;
      }

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      if (!e.has_visual_children && !e.control.isNull()) {
        NvSegmentedControlWidget& ctrl = *e.control;
        ctrl.sync_segments(e.default_font);
        const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
        if (ctrl.layoutDirection() != want_dir) ctrl.setLayoutDirection(want_dir);
        if (ctrl.isEnabled() != enabled) ctrl.setEnabled(enabled);
        if (changed) {
          nv::qt_util::apply_accent_palette(ctrl, e.default_palette, e.state.tint);
          const QString css = segmented_style_sheet(e.state);
          if (ctrl.styleSheet() != css) ctrl.setStyleSheet(css);
        }
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        const QString val_text = nv::qt::scene_string(e.state.selected_label());
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Grouping;
          if (!a11y.has_label) s.label = label;
          s.value_text = val_text;
          s.focusable = enabled;
          s.disabled = !enabled;
        });
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) {
      options_cache_.erase(it.id);
      teardown_entry(it.id);
    }
  }

  bool focus(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget == nullptr) return false;
    if (auto* ctrl = dynamic_cast<NvSegmentedControlWidget*>(widget)) {
      ctrl->focus_preferred_segment();
      return true;
    }
    widget->setFocus(Qt::OtherFocusReason);
    return true;
  }

  void blur(QtWidgetSyncContext&, QWidget*& widget) override {
    nv::qt_util::clear_focus_within(widget);
  }

  void clear() noexcept override {
    options_cache_.clear();
    for (auto& [id, e] : entries_) nv::qt_util::detach_control_entry(e.get());
    entries_.clear();
  }

 private:
  // Ask the same styled, checked button used by the live row for the largest
  // size hint. Equal-width segments have to fit every potential selection.
  bool probe_native_segments(const NvLeafMeasureInput& input, float& w, float& h) const {
    const auto* app = QCoreApplication::instance();
    if (!qobject_cast<const QApplication*>(app) || app->thread() != QThread::currentThread()) return false;
    if (!probe_) {
      probe_ = std::make_unique<QWidget>();
      probe_->setObjectName(QStringLiteral("nvSegRoot"));
      button_ = new NvSegmentButton(nullptr, nullptr, 0u, probe_.get());
      probe_->setStyleSheet(segmented_style_sheet(SegmentedControlResolvedState{}));
      button_->setChecked(true);
    }
    float size;
    uint16_t weight;
    host::leaf_authored_font_or(input, 0.0f, 0u, size, weight);
    nv::qt_util::apply_control_font(*button_, QApplication::font(probe_.get()), {},
                                    size > 0 ? std::optional{size} : std::nullopt,
                                    weight > 0 ? std::optional{weight} : std::nullopt);
    QSize widest;
    uint32_t count = 0;
    const auto measure = [&](std::string_view text) {
      button_->setText(nv::qt::scene_string(text));
      widest = widest.expandedTo(button_->sizeHint());
      ++count;
    };
    nv::segmented_control::for_each_segment_label(input, measure);
    if (count == 0u) measure({});
    const float inset = 2.0f * (nv::segmented_control::policy_inner_inset_px() + kTrackBorder);
    w = inset + static_cast<float>(count) *
                    std::max(static_cast<float>(widest.width()), nv::segmented_control::policy_min_segment_width_px());
    h = inset + static_cast<float>(widest.height());
    return widest.isValid();
  }

  mutable std::unique_ptr<QWidget> probe_;
  mutable NvSegmentButton* button_ = nullptr;
  mutable host::LeafNativeHeight native_h_;

  void teardown_entry(uint32_t id) {
    nv::qt_util::teardown_widget_entry(entries_, id, &nv::qt_util::detach_control_entry<SegmentedWidgetEntry>);
  }

  nv::segmented_control::SegmentedOptionsCache options_cache_;
  std::unordered_map<uint32_t, std::unique_ptr<SegmentedWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_segmented_control_component() {
  return std::make_unique<QtWidgetSegmentedControlComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_segmented_control_component() { return nullptr; }
#endif

}  // namespace nv::segmented_control_qt
