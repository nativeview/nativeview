// Accessibility semantics of one node (`nv.accessibility`, `nv.interaction`, node kind, and
// native-view components) mapped onto Qt's accessibility model, shared by Widgets and Quick.
#pragma once

#include <nv/host/ascii.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/scene_nodes.hpp>

#include <QAccessible>
#include <QList>
#include <QPair>
#include <QString>

#include <cmath>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

class QObject;

namespace nv::qt {

struct NodeSemantics {
  QAccessible::Role role = QAccessible::Grouping;
  QString label;        // name: explicit label, else text / image alt / input placeholder
  QString hint;         // description
  QString key_shortcuts;  // ARIA `aria-keyshortcuts` -> `QAccessible::Accelerator`
  QString value_text;
  QString placeholder;
  uint8_t level = 0u;   // heading level
  std::optional<uint8_t> checked;
  std::optional<uint8_t> selected;
  std::optional<uint8_t> current;
  std::optional<uint8_t> expanded;
  std::optional<uint8_t> pressed;
  float value_now = NAN;
  float value_min = NAN;
  float value_max = NAN;
  bool disabled = false;
  bool hidden = false;
  bool focusable = false;
  bool activatable = false;  // has a press action (subscribed to Press, or a link)
  bool secure = false;
  bool multiline = false;
  bool read_only = false;
  bool required = false;
  bool search = false;
  bool modal = false;
  std::optional<uint8_t> live;
  bool invalid = false;
  bool busy = false;
  bool multiselectable = false;
  std::optional<uint8_t> orientation;
  std::optional<uint8_t> autocomplete;
  std::string controls;
  std::string labelled_by;
  std::string described_by;
  std::string active_descendant;
  uint32_t pos_in_set = 0u;
  uint32_t set_size = 0u;

  friend bool operator==(const NodeSemantics& a, const NodeSemantics& b) noexcept;
};

[[nodiscard]] NodeSemantics node_semantics(const host::NodeData& node,
                                           std::optional<host::AriaRelations> relations = std::nullopt);
void fill_computed_accessible_name(NodeSemantics& sem, const host::SceneReader& scene,
                                   const host::SceneTables& tables, const host::NodeData& node,
                                   const std::optional<host::AriaRelations>& relations);

[[nodiscard]] QAccessible::State accessible_state(const NodeSemantics& s) noexcept;
/// Accessible value: `value_text`, else `value_now` when finite, else empty.
[[nodiscard]] QString accessible_value(const NodeSemantics& s);

/// Posts the accessibility events (name / description / value / state) for `before` → `after`
/// of `target` (only while accessibility is active).
/// The `QAccessible::Role` of an ARIA role (`nullopt` / unknown: `Grouping`).
[[nodiscard]] QAccessible::Role qt_role(std::optional<uint8_t> role) noexcept;

void notify_semantics_change(QAccessibleInterface* target, const NodeSemantics& before, const NodeSemantics& after);
void notify_semantics_change(QObject* target, const NodeSemantics& before, const NodeSemantics& after);

/// Implemented by host widgets that expose a node's semantics through `NvQtAccessibleWidget`.
class SemanticsCarrier {
 public:
  virtual ~SemanticsCarrier() = default;
  [[nodiscard]] virtual const NodeSemantics& semantics() const noexcept = 0;
  /// The accessible press action (no-op when the node has none).
  virtual void activate() {}
  /// ARIA relations resolved to live `QAccessibleInterface*` peers.
  [[nodiscard]] virtual QList<QPair<QAccessibleInterface*, QAccessible::Relation>> accessible_relations(
      QAccessible::Relation) const {
    return {};
  }
  /// Resolved `aria-activedescendant` interface when present, else nullptr.
  [[nodiscard]] virtual QAccessibleInterface* active_descendant_interface() const { return nullptr; }
};

/// The press action while `s` is activatable and enabled.
[[nodiscard]] QStringList press_action_names(const NodeSemantics& s);
[[nodiscard]] bool is_press_action(const NodeSemantics& s, const QString& name);
[[nodiscard]] QStringList press_action_key_bindings(const NodeSemantics& s, const QString& action);

/// Value (`value_now` / min / max; app-controlled, read-only) and attributes (heading level)
/// interfaces over a node's semantics, shared by the widget and the Qt Quick node interfaces.
class SemanticsInterfaces : public QAccessibleValueInterface, public QAccessibleAttributesInterface {
 public:
  [[nodiscard]] virtual const NodeSemantics& accessible_semantics() const = 0;
  /// `this` as the Value (only with a finite `value_now`) / Attributes interface, else nullptr.
  [[nodiscard]] void* semantics_interface(QAccessible::InterfaceType t);

  QVariant currentValue() const override;
  void setCurrentValue(const QVariant&) override {}
  QVariant maximumValue() const override;
  QVariant minimumValue() const override;
  QVariant minimumStepSize() const override { return {}; }
  QList<QAccessible::Attribute> attributeKeys() const override;
  QVariant attributeValue(QAccessible::Attribute key) const override;
};

/// Dynamic property on a widget whose subtree is inert under an open modal: hidden from
/// accessibility (never disabled).
inline constexpr const char* kInertProperty = "nvInert";

/// Installs (once) the accessible-interface factory for `SemanticsCarrier` widgets.
void install_accessible_factory();

}  // namespace nv::qt
