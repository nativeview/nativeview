// Adaptive Cards 1.5 customization card emitter for `IWidgetProvider2::OnCustomizationRequested`
// (`IsCustomizable="true"`). Emits an `Input.ChoiceSet` populated from `WidgetConfigOption`s plus
// `Action.Execute(verb: "nve.config.save", associatedInputs: "auto")`.
#pragma once

#include <cstddef>
#include <optional>
#include <span>
#include <string>
#include <string_view>

#include <nve/widgets/windows/json_writer.hpp>
#include <nve/widgets/windows/widget_codec.hpp>

namespace nve::widgets_windows {

/// Canonical AC 1.5 action verb submitted by the customization card save button.
inline constexpr std::string_view kConfigSaveVerb = "nve.config.save";
/// Canonical AC 1.5 action verb dismissing the customization card without modifying `CustomState`.
inline constexpr std::string_view kConfigCancelVerb = "nve.config.cancel";
/// Canonical `Input.ChoiceSet` element id read back from `OnActionInvoked` data JSON.
inline constexpr std::string_view kConfigChoiceInputId = "nve_config_id";

/// Options controlling customization card layout and labels.
struct CustomizationCardOptions {
  std::string_view title = "Widget Settings";
  std::string_view input_id = kConfigChoiceInputId;
  std::string_view placeholder = "Select an option";
  std::string_view selected_id{};
  std::string_view save_label = "Save";
  std::string_view cancel_label = "Cancel";
  std::string_view close_label = "Close";
  std::string_view empty_message = "No configuration options available.";
  size_t max_bytes = MAX_ADAPTIVE_CARD_BYTES;
};

/// Streams a complete AC 1.5 customization card for `options` into `writer`.
/// Returns `true` iff the complete valid JSON object fits within `writer.max_bytes()`.
[[nodiscard]] inline bool write_customization_card(JsonWriter& writer,
                                                   std::span<const WidgetConfigOption> options,
                                                   const CustomizationCardOptions& opts = {}) {
  const std::string_view input_id = opts.input_id.empty() ? kConfigChoiceInputId : opts.input_id;
  const std::string_view title = opts.title.empty() ? std::string_view("Widget Settings") : opts.title;
  const std::string_view save_label = opts.save_label.empty() ? std::string_view("Save") : opts.save_label;

  std::string_view initial_value{};
  if (!options.empty()) {
    if (!opts.selected_id.empty()) {
      for (const WidgetConfigOption& opt : options) {
        if (opt.id == opts.selected_id) {
          initial_value = opt.id;
          break;
        }
      }
    }
    if (initial_value.empty()) initial_value = options.front().id;
  }

  writer.begin_object();
  writer.key("type");
  writer.str("AdaptiveCard");
  writer.key("version");
  writer.str("1.5");
  writer.key("$schema");
  writer.str("http://adaptivecards.io/schemas/adaptive-card.json");

  writer.key("body");
  writer.begin_array();

  writer.begin_object();
  writer.key("type");
  writer.str("TextBlock");
  writer.key("text");
  writer.str(title);
  writer.key("wrap");
  writer.boolean(true);
  writer.key("size");
  writer.str("medium");
  writer.key("weight");
  writer.str("bolder");
  writer.end_object();

  if (options.empty()) {
    writer.begin_object();
    writer.key("type");
    writer.str("TextBlock");
    writer.key("text");
    writer.str(opts.empty_message);
    writer.key("wrap");
    writer.boolean(true);
    writer.key("isSubtle");
    writer.boolean(true);
    writer.end_object();
  } else {
    writer.begin_object();
    writer.key("type");
    writer.str("Input.ChoiceSet");
    writer.key("id");
    writer.str(input_id);
    writer.key("style");
    writer.str("compact");
    writer.key("isMultiSelect");
    writer.boolean(false);
    if (!opts.placeholder.empty()) {
      writer.key("placeholder");
      writer.str(opts.placeholder);
    }
    if (!initial_value.empty()) {
      writer.key("value");
      writer.str(initial_value);
    }
    writer.key("choices");
    writer.begin_array();
    std::string combined;
    for (const WidgetConfigOption& opt : options) {
      writer.begin_object();
      writer.key("title");
      if (opt.subtitle.has_value() && !opt.subtitle->empty()) {
        combined.clear();
        combined.reserve(opt.title.size() + opt.subtitle->size() + 5u);
        combined.append(opt.title);
        combined.append(" \xE2\x80\x94 ");
        combined.append(*opt.subtitle);
        writer.str(combined);
      } else {
        writer.str(opt.title);
      }
      writer.key("value");
      writer.str(opt.id);
      writer.end_object();
    }
    writer.end_array();
    writer.end_object();
  }

  writer.end_array();

  writer.key("actions");
  writer.begin_array();
  if (!options.empty()) {
    writer.begin_object();
    writer.key("type");
    writer.str("Action.Execute");
    writer.key("title");
    writer.str(save_label);
    writer.key("verb");
    writer.str(kConfigSaveVerb);
    writer.key("associatedInputs");
    writer.str("auto");
    writer.end_object();
  }
  const std::string_view dismiss_label =
      options.empty() ? (opts.close_label.empty() ? std::string_view("Close") : opts.close_label)
                      : (opts.cancel_label.empty() ? std::string_view("Cancel") : opts.cancel_label);
  writer.begin_object();
  writer.key("type");
  writer.str("Action.Execute");
  writer.key("title");
  writer.str(dismiss_label);
  writer.key("verb");
  writer.str(kConfigCancelVerb);
  writer.key("associatedInputs");
  writer.str("none");
  writer.end_object();
  writer.end_array();

  writer.end_object();
  return writer.finished();
}

/// Convenience helper returning an owned AC 1.5 customization card JSON string, or `std::nullopt`
/// if it exceeds `opts.max_bytes`.
[[nodiscard]] inline std::optional<std::string> build_customization_card_json(
    std::span<const WidgetConfigOption> options, const CustomizationCardOptions& opts = {}) {
  JsonWriter writer(opts.max_bytes);
  if (!write_customization_card(writer, options, opts)) return std::nullopt;
  return writer.take_string();
}

}  // namespace nve::widgets_windows
