#include <nv/qt/semantics.hpp>

#include <nv/qt/host.hpp>
#include <nv/qt/text.hpp>

#include <nv/generated/nv_scene_facts.generated.hpp>

#include <QAccessibleWidget>
#include <QHash>
#include <QKeyEvent>
#include <QWidget>
#include <mutex>

namespace nv::qt {

bool operator==(const NodeSemantics& a, const NodeSemantics& b) noexcept {
  const auto same = [](float x, float y) { return (std::isnan(x) && std::isnan(y)) || x == y; };
  return a.role == b.role && a.label == b.label && a.hint == b.hint && a.key_shortcuts == b.key_shortcuts &&
         a.value_text == b.value_text &&
         a.placeholder == b.placeholder && a.level == b.level && a.checked == b.checked && a.selected == b.selected &&
         a.current == b.current && a.expanded == b.expanded && a.pressed == b.pressed && same(a.value_now, b.value_now) &&
         same(a.value_min, b.value_min) && same(a.value_max, b.value_max) && a.disabled == b.disabled &&
         a.hidden == b.hidden && a.focusable == b.focusable && a.activatable == b.activatable &&
         a.secure == b.secure && a.multiline == b.multiline && a.read_only == b.read_only &&
         a.required == b.required && a.search == b.search &&
         a.modal == b.modal && a.live == b.live && a.invalid == b.invalid && a.busy == b.busy &&
         a.multiselectable == b.multiselectable && a.orientation == b.orientation &&
         a.autocomplete == b.autocomplete && a.controls == b.controls && a.labelled_by == b.labelled_by &&
         a.described_by == b.described_by && a.active_descendant == b.active_descendant &&
         a.pos_in_set == b.pos_in_set && a.set_size == b.set_size;
}

QAccessible::Role qt_role(std::optional<uint8_t> role) noexcept {
  if (!role.has_value()) return QAccessible::Grouping;
  switch (*role) {
    case NV_ARIA_ROLE_BUTTON: return QAccessible::Button;
    case NV_ARIA_ROLE_LINK: return QAccessible::Link;
    case NV_ARIA_ROLE_HEADING: return QAccessible::Heading;
    case NV_ARIA_ROLE_TEXT:
    case NV_ARIA_ROLE_CODE: return QAccessible::StaticText;
    case NV_ARIA_ROLE_CODE_BLOCK: return QAccessible::Paragraph;
    case NV_ARIA_ROLE_IMAGE: return QAccessible::Graphic;
    case NV_ARIA_ROLE_TEXT_BOX:
    case NV_ARIA_ROLE_SEARCH_BOX: return QAccessible::EditableText;
    case NV_ARIA_ROLE_SCROLL_AREA:
    case NV_ARIA_ROLE_TAB_PANEL: return QAccessible::Pane;
    case NV_ARIA_ROLE_CHECKBOX: return QAccessible::CheckBox;
    case NV_ARIA_ROLE_SWITCH:
#if QT_VERSION >= QT_VERSION_CHECK(6, 11, 0)
      return QAccessible::Switch;
#else
      return QAccessible::CheckBox;
#endif
    case NV_ARIA_ROLE_RADIO: return QAccessible::RadioButton;
    case NV_ARIA_ROLE_SLIDER: return QAccessible::Slider;
    case NV_ARIA_ROLE_TAB: return QAccessible::PageTab;
    case NV_ARIA_ROLE_TAB_LIST: return QAccessible::PageTabList;
    case NV_ARIA_ROLE_DIALOG: return QAccessible::Dialog;
    case NV_ARIA_ROLE_ALERT_DIALOG:
    case NV_ARIA_ROLE_ALERT: return QAccessible::AlertMessage;
    case NV_ARIA_ROLE_STATUS: return QAccessible::StatusBar;
    case NV_ARIA_ROLE_TOOLTIP: return QAccessible::ToolTip;
    case NV_ARIA_ROLE_NAVIGATION:
    case NV_ARIA_ROLE_MAIN:
    case NV_ARIA_ROLE_BANNER:
    case NV_ARIA_ROLE_REGION: return QAccessible::Section;
    case NV_ARIA_ROLE_ARTICLE: return QAccessible::Document;
    case NV_ARIA_ROLE_COMPLEMENTARY: return QAccessible::ComplementaryContent;
    case NV_ARIA_ROLE_CONTENT_INFO: return QAccessible::Footer;
    case NV_ARIA_ROLE_FORM: return QAccessible::Form;
    case NV_ARIA_ROLE_GROUP: return QAccessible::Grouping;
    case NV_ARIA_ROLE_LIST:
    case NV_ARIA_ROLE_LIST_BOX: return QAccessible::List;
    case NV_ARIA_ROLE_LIST_ITEM:
    case NV_ARIA_ROLE_OPTION: return QAccessible::ListItem;
    case NV_ARIA_ROLE_MENU: return QAccessible::PopupMenu;
    case NV_ARIA_ROLE_MENU_ITEM: return QAccessible::MenuItem;
    case NV_ARIA_ROLE_SEPARATOR: return QAccessible::Separator;
    case NV_ARIA_ROLE_PRESENTATION: return QAccessible::NoRole;
    case NV_ARIA_ROLE_TABLE:
    case NV_ARIA_ROLE_GRID:
    case NV_ARIA_ROLE_TREE_GRID: return QAccessible::Table;
    case NV_ARIA_ROLE_ROW: return QAccessible::Row;
    case NV_ARIA_ROLE_CELL:
    case NV_ARIA_ROLE_GRID_CELL: return QAccessible::Cell;
    case NV_ARIA_ROLE_COLUMN_HEADER: return QAccessible::ColumnHeader;
    case NV_ARIA_ROLE_ROW_HEADER: return QAccessible::RowHeader;
    case NV_ARIA_ROLE_PROGRESS_BAR:
    case NV_ARIA_ROLE_METER: return QAccessible::ProgressBar;
    case NV_ARIA_ROLE_COMBO_BOX: return QAccessible::ComboBox;
    case NV_ARIA_ROLE_TREE: return QAccessible::Tree;
    case NV_ARIA_ROLE_TREE_ITEM: return QAccessible::TreeItem;
    default: return QAccessible::Grouping;  // `NONE` and future roles
  }
}

namespace {

QString qstr(std::string_view s) { return scene_string(s); }

QVariant finite_or_null(float v) { return std::isfinite(v) ? QVariant(static_cast<double>(v)) : QVariant(); }

/// Accessible interface of a `SemanticsCarrier` widget: role, name, description, value (with
/// range), heading level, ARIA states, and the press action.
class NvQtAccessibleWidget final : public QAccessibleWidget, public SemanticsInterfaces {
 public:
  NvQtAccessibleWidget(QWidget* w, SemanticsCarrier* carrier)
      : QAccessibleWidget(w, carrier->semantics().role), carrier_(carrier) {}

  const NodeSemantics& accessible_semantics() const override { return carrier_->semantics(); }

  /// Inside a subtree a modal made inert (`kInertProperty` on an ancestor).
  [[nodiscard]] bool inert() const {
    for (const QWidget* w = widget(); w != nullptr; w = w->parentWidget()) {
      if (w->property(kInertProperty).toBool()) return true;
    }
    return false;
  }

  QAccessible::Role role() const override { return carrier_->semantics().role; }

  QString text(QAccessible::Text t) const override {
    const NodeSemantics& s = carrier_->semantics();
    switch (t) {
      case QAccessible::Name: return s.label;
      case QAccessible::Description: return s.hint;
      case QAccessible::Accelerator: return s.key_shortcuts;
      case QAccessible::Value: return accessible_value(s);
      default: return QAccessibleWidget::text(t);
    }
  }

  QAccessible::State state() const override {
    QAccessible::State st = QAccessibleWidget::state();
    const QAccessible::State own = accessible_state(carrier_->semantics());
    st.disabled = st.disabled || own.disabled;
    st.invisible = st.invisible || own.invisible || inert();
    st.focusable = st.focusable || own.focusable;
    st.checkable = own.checkable;
    st.checked = own.checked;
    st.checkStateMixed = own.checkStateMixed;
    st.selectable = own.selectable;
    st.selected = own.selected;
    st.expandable = own.expandable;
    st.expanded = own.expanded;
    st.collapsed = own.collapsed;
    st.pressed = own.pressed;
    st.readOnly = own.readOnly;
    st.multiLine = own.multiLine;
    st.passwordEdit = own.passwordEdit;
    st.searchEdit = own.searchEdit;
    st.editable = own.editable;
    st.modal = own.modal;
    st.busy = own.busy;
    st.multiSelectable = own.multiSelectable;
    st.supportsAutoCompletion = own.supportsAutoCompletion;
    return st;
  }

  QList<QPair<QAccessibleInterface*, QAccessible::Relation>> relations(
      QAccessible::Relation match = QAccessible::AllRelations) const override {
    QList<QPair<QAccessibleInterface*, QAccessible::Relation>> out = QAccessibleWidget::relations(match);
    const auto extra = carrier_->accessible_relations(match);
    out.append(extra);
    return out;
  }

  QAccessibleInterface* focusChild() const override {
    if (QAccessibleInterface* active = carrier_->active_descendant_interface()) return active;
    return QAccessibleWidget::focusChild();
  }

  QStringList actionNames() const override { return press_action_names(carrier_->semantics()); }

  QStringList keyBindingsForAction(const QString& action) const override {
    return press_action_key_bindings(carrier_->semantics(), action);
  }

  void doAction(const QString& name) override {
    if (is_press_action(carrier_->semantics(), name)) carrier_->activate();
  }

  void* interface_cast(QAccessible::InterfaceType t) override {
    void* own = semantics_interface(t);
    return own != nullptr ? own : QAccessibleWidget::interface_cast(t);
  }

 private:
  SemanticsCarrier* carrier_;
};

QAccessibleInterface* accessible_factory(const QString&, QObject* object) {
  auto* widget = qobject_cast<QWidget*>(object);
  auto* carrier = dynamic_cast<SemanticsCarrier*>(object);
  return widget != nullptr && carrier != nullptr ? new NvQtAccessibleWidget(widget, carrier) : nullptr;
}

}  // namespace

QStringList press_action_names(const NodeSemantics& s) {
  return s.activatable && !s.disabled ? QStringList{QAccessibleActionInterface::pressAction()} : QStringList{};
}

bool is_press_action(const NodeSemantics& s, const QString& name) {
  return s.activatable && !s.disabled && name == QAccessibleActionInterface::pressAction();
}

QStringList press_action_key_bindings(const NodeSemantics& s, const QString& action) {
  if (!s.key_shortcuts.isEmpty() && is_press_action(s, action)) {
    return s.key_shortcuts.split(QLatin1Char(' '), Qt::SkipEmptyParts);
  }
  return {};
}

void* SemanticsInterfaces::semantics_interface(QAccessible::InterfaceType t) {
  if (t == QAccessible::ValueInterface && std::isfinite(accessible_semantics().value_now)) {
    return static_cast<QAccessibleValueInterface*>(this);
  }
  if (t == QAccessible::AttributesInterface) return static_cast<QAccessibleAttributesInterface*>(this);
  return nullptr;
}

QVariant SemanticsInterfaces::currentValue() const { return finite_or_null(accessible_semantics().value_now); }
QVariant SemanticsInterfaces::maximumValue() const { return finite_or_null(accessible_semantics().value_max); }
QVariant SemanticsInterfaces::minimumValue() const { return finite_or_null(accessible_semantics().value_min); }

QList<QAccessible::Attribute> SemanticsInterfaces::attributeKeys() const {
  QList<QAccessible::Attribute> keys;
  const NodeSemantics& s = accessible_semantics();
  if (s.level != 0u) keys.push_back(QAccessible::Attribute::Level);
#if QT_VERSION >= QT_VERSION_CHECK(6, 11, 0)
  if (s.orientation.has_value()) keys.push_back(QAccessible::Attribute::Orientation);
#endif
  if (s.pos_in_set != 0u || s.set_size != 0u) keys.push_back(QAccessible::Attribute::Custom);
  return keys;
}

QVariant SemanticsInterfaces::attributeValue(QAccessible::Attribute key) const {
  const NodeSemantics& s = accessible_semantics();
  if (key == QAccessible::Attribute::Level && s.level != 0u) return QVariant(static_cast<int>(s.level));
#if QT_VERSION >= QT_VERSION_CHECK(6, 11, 0)
  if (key == QAccessible::Attribute::Orientation && s.orientation.has_value()) {
    return QVariant::fromValue(*s.orientation == NV_ARIA_ORIENTATION_VERTICAL ? Qt::Vertical : Qt::Horizontal);
  }
#endif
  if (key == QAccessible::Attribute::Custom && (s.pos_in_set != 0u || s.set_size != 0u)) {
    QHash<QString, QString> attrs;
    if (s.pos_in_set != 0u) attrs.insert(QStringLiteral("posinset"), QString::number(s.pos_in_set));
    if (s.set_size != 0u) attrs.insert(QStringLiteral("setsize"), QString::number(s.set_size));
    return QVariant::fromValue(attrs);
  }
  return QVariant();
}

NodeSemantics node_semantics(const host::NodeData& node, std::optional<host::AriaRelations> relations) {
  NodeSemantics s;
  s.role = qt_role(host::aria_role(node));
  const host::AccessibilityData& a = node.a11y;
  s.disabled = node.interaction.disabled;
  s.hidden = a.hidden || a.until_found || node.interaction.inert || node.display_none || node.visibility_hidden;
  s.focusable = node.interaction.focusable;
  s.activatable = node.wants(NV_INTERACTION_EVENT_PRESS);
  if (s.hidden) { if (!node.debug_id.id.empty()) s.label = qstr(host::raw_accessible_label(node)); return s; }
  if (host::is_effective_presentation(node)) return s;
  s.label = qstr(host::accessible_label(node));
  s.hint = qstr(a.hint);
  s.key_shortcuts = qstr(a.key_shortcuts);
  s.value_text = qstr(a.value_text);
  s.level = a.level;
  s.checked = a.checked;
  s.selected = a.selected;
  s.current = a.current;
  s.expanded = a.expanded;
  s.pressed = a.pressed;
  s.value_now = a.value_now;
  s.value_min = a.value_min;
  s.value_max = a.value_max;
  s.search = a.present && a.role == static_cast<uint8_t>(NV_ARIA_ROLE_SEARCH_BOX);
  s.modal = a.modal;
  s.live = a.live;
  s.invalid = a.invalid;
  s.busy = a.busy; s.multiline = a.multiline; s.read_only = a.read_only; s.required = a.required;
  s.multiselectable = a.multiselectable;
  s.orientation = a.orientation;
  s.autocomplete = a.autocomplete;
  s.pos_in_set = a.pos_in_set;
  s.set_size = a.set_size;
  if (relations) {
    s.controls.assign(relations->controls);
    s.labelled_by.assign(relations->labelled_by);
    s.described_by.assign(relations->described_by);
    s.active_descendant.assign(relations->active_descendant);
  }
  return s;
}

void fill_computed_accessible_name(NodeSemantics& sem, const host::SceneReader& scene,
                                   const host::SceneTables& tables, const host::NodeData& node,
                                   const std::optional<host::AriaRelations>& relations) {
  if (sem.hidden || host::is_effective_presentation(node)) return;
  const std::string_view lby = relations.has_value() ? relations->labelled_by : std::string_view{};
  if (lby.empty() && (!sem.label.isEmpty() || node.kind == host::NodeKind::Text ||
                      node.paragraph.has_value() ||
                      !host::role_supports_name_from_content(host::aria_role(node)))) {
    return;
  }
  thread_local host::AccNameScratch acc_scratch;
  std::string computed;
  host::compute_accessible_name_into(scene, tables, node.index, computed, acc_scratch, lby);
  if (!computed.empty()) sem.label = qstr(computed);
}

QAccessible::State accessible_state(const NodeSemantics& s) noexcept {
  QAccessible::State st;
  st.disabled = s.disabled;
  st.invisible = s.hidden;
  st.focusable = s.focusable;
  st.checkable = s.checked.has_value();
  st.checked = s.checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE);
  st.checkStateMixed = s.checked == static_cast<uint8_t>(NV_ARIA_TRI_STATE_MIXED);
  st.selectable = s.selected.has_value() || s.current.has_value();
  st.selected = s.selected == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE) || s.current.has_value();
  st.expandable = s.expanded.has_value();
  st.expanded = s.expanded == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE);
  st.collapsed = s.expanded == static_cast<uint8_t>(NV_ARIA_TRI_STATE_FALSE);
  st.pressed = s.pressed == static_cast<uint8_t>(NV_ARIA_TRI_STATE_TRUE);
  const bool editable = s.role == QAccessible::EditableText;
  st.editable = editable && !s.read_only;
  st.readOnly = s.read_only;
  st.multiLine = editable && s.multiline;
  st.passwordEdit = editable && s.secure;
  st.searchEdit = editable && s.search;
  st.modal = s.modal;
  st.busy = s.busy;
  st.multiSelectable = s.multiselectable;
  st.supportsAutoCompletion = s.autocomplete.has_value() && *s.autocomplete != NV_ARIA_AUTO_COMPLETE_NONE;
  return st;
}

QString accessible_value(const NodeSemantics& s) {
  if (!s.value_text.isEmpty()) return s.value_text;
  return std::isfinite(s.value_now) ? QString::number(static_cast<double>(s.value_now)) : QString();
}

void notify_semantics_change(QObject* target, const NodeSemantics& before, const NodeSemantics& after) {
  if (target == nullptr || !QAccessible::isActive()) return;
  notify_semantics_change(QAccessible::queryAccessibleInterface(target), before, after);
}

void notify_semantics_change(QAccessibleInterface* target, const NodeSemantics& before, const NodeSemantics& after) {
  if (target == nullptr || !QAccessible::isActive()) return;
  const auto post = [&](QAccessible::Event kind) {
    QAccessibleEvent ev(target, kind);
    QAccessible::updateAccessibility(&ev);
  };
  if (before.label != after.label) post(QAccessible::NameChanged);
  if (before.hint != after.hint) post(QAccessible::DescriptionChanged);
  if (before.key_shortcuts != after.key_shortcuts) post(QAccessible::AcceleratorChanged);
  if (accessible_value(before) != accessible_value(after)) {
    const QVariant val = std::isfinite(after.value_now)
        ? QVariant(static_cast<double>(after.value_now))
        : QVariant(accessible_value(after));
    QAccessibleValueChangeEvent ev(target, val);
    QAccessible::updateAccessibility(&ev);
  }
  const QAccessible::State a = accessible_state(before);
  const QAccessible::State b = accessible_state(after);
  QAccessible::State changed;
  changed.disabled = a.disabled != b.disabled;
  changed.invisible = a.invisible != b.invisible;
  changed.checked = a.checked != b.checked || a.checkStateMixed != b.checkStateMixed;
  changed.selected = a.selected != b.selected;
  changed.expanded = a.expanded != b.expanded || a.collapsed != b.collapsed;
  changed.pressed = a.pressed != b.pressed;
  changed.readOnly = a.readOnly != b.readOnly;
  changed.modal = a.modal != b.modal;
  changed.busy = a.busy != b.busy;
  changed.multiSelectable = a.multiSelectable != b.multiSelectable;
  if (changed.disabled || changed.invisible || changed.checked || changed.selected || changed.expanded ||
      changed.pressed || changed.readOnly || changed.modal || changed.busy || changed.multiSelectable) {
    QAccessibleStateChangeEvent ev(target, changed);
    QAccessible::updateAccessibility(&ev);
  }
  if (before.active_descendant != after.active_descendant && !after.active_descendant.empty()) {
    post(QAccessible::ActiveDescendantChanged);
  }
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
  if (after.live.has_value() && *after.live != NV_ARIA_LIVE_OFF && !after.hidden) {
    const QString msg = !after.label.isEmpty() ? after.label : accessible_value(after);
    const QString prev = !before.label.isEmpty() ? before.label : accessible_value(before);
    if (!msg.isEmpty() && (msg != prev || before.live != after.live)) {
      QAccessibleAnnouncementEvent ev(target, msg);
      ev.setPoliteness(*after.live == NV_ARIA_LIVE_ASSERTIVE ? QAccessible::AnnouncementPoliteness::Assertive
                                                              : QAccessible::AnnouncementPoliteness::Polite);
      QAccessible::updateAccessibility(&ev);
    }
  }
#endif
}

void install_accessible_factory() {
  static std::once_flag once;
  std::call_once(once, [] { QAccessible::installFactory(&accessible_factory); });
}

uint16_t qt_buttons_mask(Qt::MouseButtons bs) noexcept {
  return static_cast<uint16_t>((bs.testFlag(Qt::LeftButton) ? 1u : 0u) | (bs.testFlag(Qt::RightButton) ? 2u : 0u) |
                               (bs.testFlag(Qt::MiddleButton) ? 4u : 0u) | (bs.testFlag(Qt::BackButton) ? 8u : 0u) |
                               (bs.testFlag(Qt::ForwardButton) ? 16u : 0u));
}

uint8_t qt_button_code(Qt::MouseButton b) noexcept {
  return b == Qt::MiddleButton ? 1u : b == Qt::RightButton ? 2u
       : b == Qt::BackButton   ? 3u : b == Qt::ForwardButton ? 4u : 0u;
}

uint32_t qt_modifier_flags(Qt::KeyboardModifiers mods) noexcept {
  uint32_t flags = 0u;
  if ((mods & Qt::MetaModifier) != 0) flags |= NV_EVENT_FLAG_MOD_META;
  if ((mods & Qt::ControlModifier) != 0) flags |= NV_EVENT_FLAG_MOD_CTRL;
  if ((mods & Qt::ShiftModifier) != 0) flags |= NV_EVENT_FLAG_MOD_SHIFT;
  if ((mods & Qt::AltModifier) != 0) flags |= NV_EVENT_FLAG_MOD_ALT;
  return flags;
}

MappedQtKey map_qt_key(const QKeyEvent& event, bool composing) {
  MappedQtKey out;
  out.key_code = static_cast<uint32_t>(event.key());
  const Qt::KeyboardModifiers mods = event.modifiers();
  out.flags = qt_modifier_flags(mods);
  if (event.isAutoRepeat()) out.flags |= NV_EVENT_FLAG_MOD_REPEAT;
  if (composing) out.flags |= NV_EVENT_FLAG_COMPOSING;

  switch (event.key()) {
    case Qt::Key_Tab:
      out.key = "Tab";
      out.code = "Tab";
      return out;
    case Qt::Key_Backtab:
      out.key = "Tab";
      out.code = "Tab";
      out.flags |= NV_EVENT_FLAG_MOD_SHIFT;
      return out;
    case Qt::Key_Return:
      out.key = "Enter";
      out.code = "Enter";
      return out;
    case Qt::Key_Enter:
      out.key = "Enter";
      out.code = "NumpadEnter";
      return out;
    case Qt::Key_Escape:
      out.key = nv::host::CLOSE_KEY_ESCAPE;
      out.code = "Escape";
      return out;
    case Qt::Key_Backspace:
      out.key = "Backspace";
      out.code = "Backspace";
      return out;
    case Qt::Key_Delete:
      out.key = "Delete";
      out.code = "Delete";
      return out;
    case Qt::Key_Space:
      out.key = " ";
      out.code = "Space";
      return out;
    case Qt::Key_Left:
      out.key = "ArrowLeft";
      out.code = "ArrowLeft";
      return out;
    case Qt::Key_Right:
      out.key = "ArrowRight";
      out.code = "ArrowRight";
      return out;
    case Qt::Key_Up:
      out.key = "ArrowUp";
      out.code = "ArrowUp";
      return out;
    case Qt::Key_Down:
      out.key = "ArrowDown";
      out.code = "ArrowDown";
      return out;
    case Qt::Key_Home:
      out.key = "Home";
      out.code = "Home";
      return out;
    case Qt::Key_End:
      out.key = "End";
      out.code = "End";
      return out;
    case Qt::Key_PageUp:
      out.key = "PageUp";
      out.code = "PageUp";
      return out;
    case Qt::Key_PageDown:
      out.key = "PageDown";
      out.code = "PageDown";
      return out;
    case Qt::Key_Insert:
      out.key = "Insert";
      out.code = "Insert";
      return out;
    case Qt::Key_Shift:
      out.key = "Shift";
      out.code = "ShiftLeft";
      return out;
    case Qt::Key_Control:
      out.key = "Control";
      out.code = "ControlLeft";
      return out;
    case Qt::Key_Alt:
      out.key = "Alt";
      out.code = "AltLeft";
      return out;
    case Qt::Key_Meta:
      out.key = "Meta";
      out.code = "MetaLeft";
      return out;
    default: break;
  }
  if (event.key() >= Qt::Key_F1 && event.key() <= Qt::Key_F12) {
    const std::string fn = "F" + std::to_string((event.key() - Qt::Key_F1) + 1);
    out.key = fn;
    out.code = fn;
    return out;
  }
  if (event.key() >= Qt::Key_A && event.key() <= Qt::Key_Z) {
    const char upper = static_cast<char>('A' + (event.key() - Qt::Key_A));
    out.code = std::string("Key") + upper;
  } else if (event.key() >= Qt::Key_0 && event.key() <= Qt::Key_9) {
    const char digit = static_cast<char>('0' + (event.key() - Qt::Key_0));
    out.code = std::string("Digit") + digit;
  }
  const QString text = event.text();
  if (!text.isEmpty() && text[0].isPrint()) {
    out.key = text.toStdString();
  } else if (event.key() >= Qt::Key_A && event.key() <= Qt::Key_Z) {
    const bool shift = (mods & Qt::ShiftModifier) != 0;
    out.key.assign(1u, static_cast<char>((shift ? 'A' : 'a') + (event.key() - Qt::Key_A)));
  } else if (event.key() >= Qt::Key_0 && event.key() <= Qt::Key_9) {
    out.key.assign(1u, static_cast<char>('0' + (event.key() - Qt::Key_0)));
  }
  return out;
}

Qt::CursorShape qt_cursor_shape(uint8_t cursor) noexcept {
  switch (cursor) {
    case NV_CURSOR_KIND_POINTER: return Qt::PointingHandCursor;
    case NV_CURSOR_KIND_TEXT: return Qt::IBeamCursor;
    case NV_CURSOR_KIND_GRAB: return Qt::OpenHandCursor;
    case NV_CURSOR_KIND_GRABBING: return Qt::ClosedHandCursor;
    case NV_CURSOR_KIND_NOT_ALLOWED: return Qt::ForbiddenCursor;
    case NV_CURSOR_KIND_COL_RESIZE: return Qt::SplitHCursor;
    case NV_CURSOR_KIND_ROW_RESIZE: return Qt::SplitVCursor;
    case NV_CURSOR_KIND_MOVE: return Qt::SizeAllCursor;
    case NV_CURSOR_KIND_CROSSHAIR: return Qt::CrossCursor;
    case NV_CURSOR_KIND_PROGRESS: return Qt::BusyCursor;
    case NV_CURSOR_KIND_WAIT: return Qt::WaitCursor;
    case NV_CURSOR_KIND_COPY: return Qt::DragCopyCursor;
    case NV_CURSOR_KIND_ALIAS: return Qt::DragLinkCursor;
    default: return Qt::ArrowCursor;
  }
}

}  // namespace nv::qt
