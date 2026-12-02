// `nve.toggle` Windows / Adaptive Cards 1.5 leaf: decodes `nve.toggle` rows (`checked`,
// `disabled`, `label`, `tint`) and emits an interactive AC 1.5 `Container` (`showBorder: true`,
// `roundedCorners: true`, explicit `style`) with a checked indicator, wrapped `TextBlock`, and an
// optional caller-supplied `selectAction` callback emitting `Action.Execute` (`associatedInputs:
// "none"`). NEVER emits `Input.Toggle` because Windows Widgets Board `Input.Toggle` does not fire
// `IWidgetProvider::OnActionInvoked`.
#pragma once

#include <concepts>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string_view>
#include <type_traits>

#include <nve/host/bound_table.hpp>
#include <nve/host/scene_reader.hpp>
#include <nve/toggle/nve_toggle_tables.generated.h>

namespace nve::toggle::windows {

/// Zero-dependency streaming JSON sink concept satisfied by `NveWidgetsWindows`'s `JsonWriter`.
template <class S>
concept JsonSink = requires(S& s, std::string_view sv, int64_t i, double d, bool b) {
  s.begin_object();
  s.end_object();
  s.begin_array();
  s.end_array();
  s.key(sv);
  s.str(sv);
  s.integer(i);
  s.number(d);
  s.boolean(b);
};

/// Decoded `nve.toggle` row.
struct ToggleData {
  bool checked = false;
  bool disabled = false;
  std::string_view label{};
  std::optional<host::Rgba> tint;
};

/// `nve.toggle` table reader bound to one `SceneReader`.
class ToggleTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NVE_TABLE_TOGGLE_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }

  [[nodiscard]] ToggleData at(const host::SceneReader& scene, uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    return ToggleData{
        r.boolean(NVE_TABLE_TOGGLE_CHECKED),
        r.boolean(NVE_TABLE_TOGGLE_DISABLED),
        r.str(NVE_TABLE_TOGGLE_LABEL, scene),
        r.opt_color(NVE_TABLE_TOGGLE_TINT),
    };
  }

 private:
  host::BoundTable table_;
};

/// Visual styling options for AC 1.5 `Toggle` containers.
struct ToggleEmitOptions {
  /// AC 1.5 `Container.style` when `checked && !disabled`.
  std::string_view checked_style = "accent";
  /// AC 1.5 `Container.style` when `!checked && !disabled`.
  std::string_view unchecked_style = "default";
  /// AC 1.5 `Container.style` when `disabled`.
  std::string_view disabled_style = "emphasis";
  /// UTF-8 indicator glyph for the checked state (`✓`).
  std::string_view checked_indicator = "\xE2\x9C\x93";
  /// UTF-8 indicator glyph for the unchecked state (`○`).
  std::string_view unchecked_indicator = "\xE2\x97\x8B";
  /// Optional AC 1.5 `TextBlock.color` for the checked indicator (`"good"` = green in dark & light).
  std::string_view checked_indicator_color = "good";
};

/// Helper for `selectAction` callbacks: emits a canonical AC 1.5 `Action.Execute` object with
/// `"associatedInputs": "none"` (required so Windows Widgets Board dispatches immediately without
/// gathering form inputs) and invokes `write_data(sink)` for `"data"` when supplied.
template <JsonSink Sink, class DataFn>
inline void write_execute_select_action(Sink& sink, std::string_view verb, std::string_view title,
                                        DataFn&& write_data, std::string_view style = {}) {
  sink.begin_object();
  sink.key("type");
  sink.str("Action.Execute");
  if (!title.empty()) {
    sink.key("title");
    sink.str(title);
  }
  if (!style.empty()) {
    sink.key("style");
    sink.str(style);
  }
  if (!verb.empty()) {
    sink.key("verb");
    sink.str(verb);
  }
  sink.key("associatedInputs");
  sink.str("none");
  if constexpr (!std::is_same_v<std::remove_cvref_t<DataFn>, std::nullptr_t>) {
    bool emit_data = true;
    if constexpr (requires(const DataFn& fn) { static_cast<bool>(fn); }) {
      emit_data = static_cast<bool>(write_data);
    }
    if (emit_data) {
      sink.key("data");
      write_data(sink);
    }
  }
  sink.end_object();
}

/// Emits an AC 1.5 `Action.Execute` object with `"associatedInputs": "none"` and no `"data"` block.
template <JsonSink Sink>
inline void write_execute_select_action(Sink& sink, std::string_view verb, std::string_view title = {}) {
  write_execute_select_action(sink, verb, title, nullptr);
}

/// Emits an AC 1.5 interactive `Container` for `data` into `sink`.
///
/// - Always emits `"type": "Container"`, `"showBorder": true`, `"roundedCorners": true`, explicit
///   `"style"`, and wrapped `TextBlock`s (`"wrap": true`).
/// - When `!data.disabled` and `write_select_action` is non-null, emits `"selectAction"` and calls
///   `write_select_action(sink, !data.checked)` (or `write_select_action(sink)` for 1-arg callbacks).
/// - When `data.disabled`, omits `"selectAction"` and never invokes `write_select_action`.
/// - Never emits `Input.Toggle`.
template <JsonSink Sink, class SelectActionFn>
inline void write_adaptive_card_toggle(Sink& sink, const ToggleData& data, const ToggleEmitOptions& opts,
                                       SelectActionFn&& write_select_action) {
  std::string_view style = opts.unchecked_style.empty() ? "default" : opts.unchecked_style;
  if (data.disabled) {
    style = opts.disabled_style.empty() ? "emphasis" : opts.disabled_style;
  } else if (data.checked) {
    style = opts.checked_style.empty() ? "accent" : opts.checked_style;
  }
  const std::string_view indicator = data.checked ? opts.checked_indicator : opts.unchecked_indicator;

  sink.begin_object();
  sink.key("type");
  sink.str("Container");
  sink.key("style");
  sink.str(style);
  sink.key("showBorder");
  sink.boolean(true);
  sink.key("roundedCorners");
  sink.boolean(true);

  if (!data.disabled) {
    using Fn = std::remove_cvref_t<SelectActionFn>;
    if constexpr (!std::is_same_v<Fn, std::nullptr_t>) {
      bool has_action = true;
      if constexpr (std::is_pointer_v<Fn>) {
        has_action = (write_select_action != nullptr);
      } else if constexpr (requires(const Fn& fn) { fn.operator bool(); }) {
        has_action = static_cast<bool>(write_select_action);
      }
      if (has_action) {
        sink.key("selectAction");
        if constexpr (std::invocable<SelectActionFn&, Sink&, bool>) {
          write_select_action(sink, !data.checked);
        } else {
          write_select_action(sink);
        }
      }
    }
  }

  sink.key("items");
  sink.begin_array();
  sink.begin_object();
  sink.key("type");
  sink.str("ColumnSet");
  sink.key("columns");
  sink.begin_array();

  // Indicator column.
  sink.begin_object();
  sink.key("type");
  sink.str("Column");
  sink.key("width");
  sink.str("auto");
  sink.key("verticalContentAlignment");
  sink.str("center");
  sink.key("items");
  sink.begin_array();
  sink.begin_object();
  sink.key("type");
  sink.str("TextBlock");
  sink.key("text");
  sink.str(indicator);
  sink.key("wrap");
  sink.boolean(true);
  sink.key("weight");
  sink.str("bolder");
  if (data.disabled) {
    sink.key("isSubtle");
    sink.boolean(true);
  } else if (data.checked && !opts.checked_indicator_color.empty()) {
    sink.key("color");
    sink.str(opts.checked_indicator_color);
  } else if (!data.checked) {
    sink.key("isSubtle");
    sink.boolean(true);
  }
  sink.end_object();
  sink.end_array();
  sink.end_object();

  // Label column (emitted whenever `label` is non-empty).
  if (!data.label.empty()) {
    sink.begin_object();
    sink.key("type");
    sink.str("Column");
    sink.key("width");
    sink.str("stretch");
    sink.key("verticalContentAlignment");
    sink.str("center");
    sink.key("items");
    sink.begin_array();
    sink.begin_object();
    sink.key("type");
    sink.str("TextBlock");
    sink.key("text");
    sink.str(data.label);
    sink.key("wrap");
    sink.boolean(true);
    if (data.disabled) {
      sink.key("isSubtle");
      sink.boolean(true);
    }
    sink.end_object();
    sink.end_array();
    sink.end_object();
  }

  sink.end_array();
  sink.end_object();
  sink.end_array();
  sink.end_object();
}

/// Overload for inert toggles with no `selectAction`.
template <JsonSink Sink>
inline void write_adaptive_card_toggle(Sink& sink, const ToggleData& data, const ToggleEmitOptions& opts = {}) {
  write_adaptive_card_toggle(sink, data, opts, nullptr);
}

/// Convenience overload decoding `node_index` from a bound `ToggleTable` and `SceneReader`.
template <JsonSink Sink, class SelectActionFn = std::nullptr_t>
inline void write_adaptive_card_toggle(Sink& sink, const host::SceneReader& scene, const ToggleTable& table,
                                       uint32_t node_index, const ToggleEmitOptions& opts = {},
                                       SelectActionFn&& write_select_action = nullptr) {
  write_adaptive_card_toggle(sink, table.at(scene, node_index), opts,
                             static_cast<SelectActionFn&&>(write_select_action));
}

}  // namespace nve::toggle::windows
