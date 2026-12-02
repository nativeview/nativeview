// Immutable `TableAdapterMap` (`Key64 -> TableAdapterFn`) and default Slice 5A Windows module
// adapters (`svg`, `gauge`, `progress`, `date-text`, `toggle`) plus canonical `Action.Execute`
// serialization for `nve.widget.action`.
#pragma once

#include <algorithm>
#include <cstdint>
#include <functional>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/date_text/windows/adaptive_card.hpp>
#include <nve/gauge/windows/adaptive_card.hpp>
#include <nve/generated/nve_tables.generated.h>
#include <nve/host/bound_table.hpp>
#include <nve/host/scene_reader.hpp>
#include <nve/host/xxh64.hpp>
#include <nve/progress/windows/adaptive_card.hpp>
#include <nve/svg/windows/adaptive_card.hpp>
#include <nve/toggle/windows/adaptive_card.hpp>
#include <nve/widgets/nve_widgets_tables.generated.h>
#include <nve/widgets/windows/color_map.hpp>
#include <nve/widgets/windows/detail/json_parse.hpp>
#include <nve/widgets/windows/json_writer.hpp>
#include <nve/widgets/windows/widget_codec.hpp>

namespace nve::widgets_windows {

static_assert(svg::windows::JsonSink<JsonWriter>, "JsonWriter must satisfy svg JsonSink");
static_assert(gauge::windows::JsonSink<JsonWriter>, "JsonWriter must satisfy gauge JsonSink");
static_assert(progress::windows::JsonSink<JsonWriter>, "JsonWriter must satisfy progress JsonSink");
static_assert(date_text::windows::JsonSink<JsonWriter>, "JsonWriter must satisfy date_text JsonSink");
static_assert(toggle::windows::JsonSink<JsonWriter>, "JsonWriter must satisfy toggle JsonSink");

/// Canonical verb emitted for interactive widget actions (`Button` and `Switch` `selectAction`).
inline constexpr std::string_view kWidgetActionVerb = "nve.action";

/// Borrowed flat resource payload returned by a scene resource lookup callback.
/// NEVER pass `bytes` to `nve_widget_free_buffer` — lifetime is scoped to the current render call.
struct BorrowedResource {
  uint64_t kind = 0u;
  std::span<const uint8_t> bytes{};
};

/// Callback resolving a `ResourceId` from the active widget batch (`std::nullopt` if absent).
using ResourceLookupFn = std::function<std::optional<BorrowedResource>(uint32_t resource_id)>;

/// Inherited typography and foreground adaptive paint cascaded down from ancestor containers
/// (e.g. Dioxus `rsx! { text { style: ..., "Hello" } }` where text content lives on a child node).
struct InheritedTextStyle {
  std::optional<bool> wrap{};
  std::optional<float> font_size{};
  std::optional<uint16_t> font_weight{};
  std::optional<uint32_t> max_lines{};
  std::optional<uint32_t> text_align{};
  std::optional<host::Rgba> color{};
  uint32_t fg_system = NVE_SYSTEM_COLOR_NONE;
  uint32_t fg_tone = NVE_SEMANTIC_TONE_DEFAULT;
  bool has_dark_fg = false;
  bool has_adaptive_fg = false;
  bool accentable = false;
};

/// Shared read-only lowering context passed to registered `TableAdapterFn` callbacks.
struct TableEmitContext {
  const host::SceneReader& scene;
  const ResourceLookupFn* lookup_resource = nullptr;
  int64_t effective_epoch_s = 0;
  bool is_rtl = false;
  bool prefer_svg_png_fallback = false;

  const host::BoundTable& layout;
  const host::BoundTable& visual;
  const host::BoundTable& typography;
  const host::BoundTable& interaction;
  const host::BoundTable& accessibility;
  const host::BoundTable& adaptive_paint;
  const host::BoundTable& widget_style;
  const host::BoundTable& widget_action;
  const InheritedTextStyle* inherited_text = nullptr;

  [[nodiscard]] std::optional<BorrowedResource> find_resource(uint32_t resource_id) const {
    if (resource_id == 0u || lookup_resource == nullptr || !(*lookup_resource)) return std::nullopt;
    return (*lookup_resource)(resource_id);
  }
};

/// Result of a registered table adapter invocation.
enum class AdapterResult : uint8_t {
  /// Adapter emitted one complete AC 1.5 element into `writer` (skip node's children).
  Emitted = 0u,
  /// Node had no drawable payload for this adapter; skip emitting an element.
  Skipped = 1u,
  /// Fatal validation/budget failure (e.g. invalid action payload or oversized resource).
  Error = 2u,
};

/// Stateless table adapter function pointer (`Key64 -> TableAdapterFn`, zero locks, zero allocs).
using TableAdapterFn = AdapterResult (*)(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index,
                                         std::string_view spacing);

/// Emits a canonical AC 1.5 `Action.Execute` object for a node carrying `nve.widget.action`:
///   `{ type: "Action.Execute", verb: "nve.action", associatedInputs: "none",
///      data: { actionId, schemaHash, payloadB64, hasToggleValue, toggleValue } }`
[[nodiscard]] inline bool write_widget_action_execute(JsonWriter& writer, const TableEmitContext& ctx,
                                                      uint32_t node_index, std::string_view title,
                                                      bool has_toggle_value, bool toggle_value,
                                                      std::string_view action_style = {}) {
  if (!ctx.widget_action.has(node_index)) return false;
  const host::RowRef row = ctx.widget_action.at(node_index);
  const uint64_t action_id = row.u64(NVE_TABLE_WIDGET_ACTION_ACTION_ID);
  const uint64_t schema_hash = row.u64(NVE_TABLE_WIDGET_ACTION_ACTION_SCHEMA_HASH);
  const uint32_t payload_res_id = row.bits(NVE_TABLE_WIDGET_ACTION_PAYLOAD);

  std::string payload_b64;
  if (payload_res_id != 0u) {
    const auto res = ctx.find_resource(payload_res_id);
    if (!res || res->kind != NVE_TABLE_WIDGET_ACTION_PAYLOAD_RESOURCE_KIND) return false;
    const auto canonical = decode_canonical_action_payload(res->bytes);
    if (!canonical) return false;
    payload_b64 = detail::base64_encode(*canonical);
  }

  const std::string action_id_hex = detail::format_u64_hex(action_id);
  const std::string schema_hash_hex = detail::format_u64_hex(schema_hash);

  toggle::windows::write_execute_select_action(writer, kWidgetActionVerb, title, [&](JsonWriter& dw) {
    dw.begin_object();
    dw.key("actionId");
    dw.str(action_id_hex);
    dw.key("schemaHash");
    dw.str(schema_hash_hex);
    dw.key("payloadB64");
    dw.str(payload_b64);
    dw.key("hasToggleValue");
    dw.boolean(has_toggle_value);
    dw.key("toggleValue");
    dw.boolean(has_toggle_value ? toggle_value : false);
    dw.end_object();
  }, action_style);
  return writer.ok();
}

namespace detail {

[[nodiscard]] inline bool node_is_accentable(const TableEmitContext& ctx, uint32_t node_index) noexcept {
  if (!ctx.widget_style.has(node_index)) return false;
  return (ctx.widget_style.at(node_index).bits(NVE_TABLE_WIDGET_STYLE_STYLE_FLAGS) & WIDGET_STYLE_ACCENTABLE) != 0u;
}

/// Merges `node_index`'s explicit `nve.typography`, foreground `nve.adaptive_paint`, and
/// `WIDGET_STYLE_ACCENTABLE` onto `parent`.
[[nodiscard]] inline InheritedTextStyle merge_text_style(const TableEmitContext& ctx, uint32_t node_index,
                                                         const InheritedTextStyle& parent) noexcept {
  InheritedTextStyle eff = parent;
  if (ctx.typography.has(node_index)) {
    const host::RowRef tr = ctx.typography.at(node_index);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE)) {
      eff.wrap = tr.bits(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE) != NVE_WHITE_SPACE_NO_WRAP;
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_SIZE)) eff.font_size = tr.f32(NVE_TABLE_TYPOGRAPHY_FONT_SIZE);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
      eff.font_weight = static_cast<uint16_t>(tr.bits(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT));
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_MAX_LINES)) eff.max_lines = tr.opt_u32(NVE_TABLE_TYPOGRAPHY_MAX_LINES);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN)) eff.text_align = tr.bits(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_COLOR)) eff.color = tr.opt_color(NVE_TABLE_TYPOGRAPHY_COLOR);
  }
  if (ctx.adaptive_paint.has(node_index)) {
    const host::RowRef ap = ctx.adaptive_paint.at(node_index);
    const uint32_t sys = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_FG_SYSTEM);
    const uint32_t tone = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_FG_TONE);
    const bool has_dark = ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_FG).has_value();
    if (sys != NVE_SYSTEM_COLOR_NONE || tone != NVE_SEMANTIC_TONE_DEFAULT || has_dark) {
      eff.fg_system = sys;
      eff.fg_tone = tone;
      eff.has_dark_fg = has_dark;
      eff.has_adaptive_fg = true;
    }
  }
  if (node_is_accentable(ctx, node_index)) eff.accentable = true;
  return eff;
}

template <class EmitFn>
[[nodiscard]] inline AdapterResult emit_with_optional_spacing(JsonWriter& writer, std::string_view spacing,
                                                              EmitFn&& emit_inner) {
  if (spacing.empty()) {
    return emit_inner(writer);
  }
  writer.begin_object();
  writer.key("type");
  writer.str("Container");
  writer.key("spacing");
  writer.str(spacing);
  writer.key("items");
  writer.begin_array();
  const AdapterResult ar = emit_inner(writer);
  if (ar != AdapterResult::Emitted) return ar;
  writer.end_array();
  writer.end_object();
  return writer.ok() ? AdapterResult::Emitted : AdapterResult::Error;
}

[[nodiscard]] inline std::string_view resolve_fill_style_for_node(const TableEmitContext& ctx,
                                                                  uint32_t node_index) noexcept {
  const bool accentable = node_is_accentable(ctx, node_index);
  uint32_t bg_sys = NVE_SYSTEM_COLOR_NONE;
  uint32_t bg_tone = NVE_SEMANTIC_TONE_DEFAULT;
  bool has_dark_bg = false;
  const bool has_adaptive_row = ctx.adaptive_paint.has(node_index);
  if (has_adaptive_row) {
    const host::RowRef ap = ctx.adaptive_paint.at(node_index);
    bg_sys = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BG_SYSTEM);
    bg_tone = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BG_TONE);
    has_dark_bg = ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_BG).has_value();
  }
  const host::Rgba bg =
      ctx.visual.has(node_index) ? ctx.visual.at(node_index).opt_color(NVE_TABLE_VISUAL_BACKGROUND).value_or(host::Rgba{})
                                 : host::Rgba{};
  const std::string_view style = resolve_container_style(bg_sys, bg_tone, has_dark_bg, bg, accentable, has_adaptive_row);
  return style.empty() || style == "default" ? std::string_view("accent") : style;
}

inline AdapterResult default_svg_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index,
                                         std::string_view spacing) {
  svg::SvgTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  const svg::SvgData data = table.at(node_index);
  if (data.picture == 0u) return AdapterResult::Skipped;
  const auto res = ctx.find_resource(data.picture);
  if (!res || res->kind != svg::kSvgPictureKind.value) return AdapterResult::Error;

  svg::windows::AdaptiveCardImageOptions opts{};
  opts.is_rtl = ctx.is_rtl;
  opts.prefer_png_fallback = ctx.prefer_svg_png_fallback;
  if (ctx.layout.has(node_index)) {
    const host::RowRef lr = ctx.layout.at(node_index);
    const host::LengthValue w = lr.length(NVE_TABLE_LAYOUT_WIDTH);
    const host::LengthValue h = lr.length(NVE_TABLE_LAYOUT_HEIGHT);
    if (w.unit == NVE_LENGTH_POINTS && w.value > 0.0f) opts.svg.width_px = w.value;
    if (h.unit == NVE_LENGTH_POINTS && h.value > 0.0f) opts.svg.height_px = h.value;
  }
  if (ctx.accessibility.has(node_index)) {
    opts.alt_text = ctx.accessibility.at(node_index).str(NVE_TABLE_ACCESSIBILITY_LABEL, ctx.scene);
  }
  return emit_with_optional_spacing(writer, spacing, [&](JsonWriter& w) {
    if (!svg::windows::write_adaptive_card_image(w, table, node_index, res->bytes, opts)) {
      return AdapterResult::Error;
    }
    return w.ok() ? AdapterResult::Emitted : AdapterResult::Error;
  });
}

inline AdapterResult default_gauge_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index,
                                           std::string_view spacing) {
  gauge::windows::GaugeTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  gauge::windows::GaugeEmitOptions opts{};
  opts.fill_style = resolve_fill_style_for_node(ctx, node_index);
  if (ctx.layout.has(node_index)) {
    const host::LengthValue w = ctx.layout.at(node_index).length(NVE_TABLE_LAYOUT_WIDTH);
    if (w.unit == NVE_LENGTH_POINTS && w.value >= 16.0f && w.value <= 256.0f) {
      opts.ring_size_px = static_cast<uint32_t>(w.value);
    }
  }
  return emit_with_optional_spacing(writer, spacing, [&](JsonWriter& w) {
    gauge::windows::write_adaptive_card_gauge(w, ctx.scene, table, node_index, opts);
    return w.ok() ? AdapterResult::Emitted : AdapterResult::Error;
  });
}

inline AdapterResult default_progress_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index,
                                              std::string_view spacing) {
  progress::windows::ProgressTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  progress::windows::ProgressEmitOptions opts{};
  opts.fill_style = resolve_fill_style_for_node(ctx, node_index);
  if (ctx.accessibility.has(node_index)) {
    opts.accessible_label = ctx.accessibility.at(node_index).str(NVE_TABLE_ACCESSIBILITY_LABEL, ctx.scene);
  }
  return emit_with_optional_spacing(writer, spacing, [&](JsonWriter& w) {
    progress::windows::write_adaptive_card_progress(w, table, node_index, ctx.effective_epoch_s, opts);
    return w.ok() ? AdapterResult::Emitted : AdapterResult::Error;
  });
}

inline AdapterResult default_date_text_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index,
                                               std::string_view spacing) {
  date_text::windows::DateTextTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  const InheritedTextStyle base = ctx.inherited_text != nullptr ? *ctx.inherited_text : InheritedTextStyle{};
  const InheritedTextStyle eff = merge_text_style(ctx, node_index, base);
  date_text::windows::DateTextEmitOptions opts{};
  if (eff.font_size.has_value()) opts.font_size_px = *eff.font_size;
  if (eff.font_weight.has_value()) opts.font_weight = *eff.font_weight;
  if (eff.wrap.has_value()) opts.wrap = *eff.wrap;
  if (eff.text_align.has_value()) opts.horizontal_alignment = map_text_align(*eff.text_align, ctx.is_rtl);
  const ResolvedTextColor resolved =
      resolve_text_color(eff.fg_system, eff.fg_tone, eff.has_dark_fg, eff.color, eff.accentable, eff.has_adaptive_fg);
  opts.color = resolved.color;
  opts.is_subtle = resolved.is_subtle;
  return emit_with_optional_spacing(writer, spacing, [&](JsonWriter& w) {
    date_text::windows::write_adaptive_card_date_text(w, ctx.scene, table, node_index, ctx.effective_epoch_s, opts);
    return w.ok() ? AdapterResult::Emitted : AdapterResult::Error;
  });
}

inline AdapterResult default_toggle_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index,
                                            std::string_view spacing) {
  toggle::windows::ToggleTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  toggle::windows::ToggleData data = table.at(ctx.scene, node_index);
  if (ctx.interaction.has(node_index) && ctx.interaction.at(node_index).boolean(NVE_TABLE_INTERACTION_DISABLED)) {
    data.disabled = true;
  }
  toggle::windows::ToggleEmitOptions opts{};
  // Windows 11 Widgets Board dark-mode HostConfig inherits a pale light-theme background for
  // `Container.style: "accent"`, making checked toggles harsh white boxes in dark mode.
  // Use `"emphasis"` (translucent theme-native tint) paired with a `"good"` green checkmark.
  opts.checked_style = "emphasis";

  const bool has_action = !data.disabled && ctx.widget_action.has(node_index);
  return emit_with_optional_spacing(writer, spacing, [&](JsonWriter& w) {
    bool action_ok = true;
    if (has_action) {
      toggle::windows::write_adaptive_card_toggle(w, data, opts, [&](JsonWriter& aw, bool next_checked) {
        action_ok = write_widget_action_execute(aw, ctx, node_index, data.label, true, next_checked);
      });
    } else {
      toggle::windows::write_adaptive_card_toggle(w, data, opts);
    }
    return (action_ok && w.ok()) ? AdapterResult::Emitted : AdapterResult::Error;
  });
}

}  // namespace detail

/// Immutable, lock-free `Key64 -> TableAdapterFn` registry supplied once at emitter construction.
class TableAdapterMap {
 public:
  struct Entry {
    host::Key64 key{};
    TableAdapterFn fn = nullptr;
  };

  class Builder {
   public:
    Builder& with_defaults() {
      set(host::Key64{NVE_TABLE_SVG_KEY}, &detail::default_svg_adapter);
      set(host::Key64{NVE_TABLE_GAUGE_KEY}, &detail::default_gauge_adapter);
      set(host::Key64{NVE_TABLE_PROGRESS_KEY}, &detail::default_progress_adapter);
      set(host::Key64{NVE_TABLE_DATE_TEXT_KEY}, &detail::default_date_text_adapter);
      set(host::Key64{NVE_TABLE_TOGGLE_KEY}, &detail::default_toggle_adapter);
      return *this;
    }

    Builder& set(host::Key64 key, TableAdapterFn fn) {
      if (fn == nullptr) return *this;
      for (Entry& e : entries_) {
        if (e.key == key) {
          e.fn = fn;
          return *this;
        }
      }
      entries_.push_back(Entry{key, fn});
      return *this;
    }

    [[nodiscard]] TableAdapterMap build() const {
      std::vector<Entry> sorted = entries_;
      std::sort(sorted.begin(), sorted.end(),
                [](const Entry& a, const Entry& b) noexcept { return a.key.value < b.key.value; });
      return TableAdapterMap(std::move(sorted));
    }

   private:
    std::vector<Entry> entries_;
  };

  TableAdapterMap() = default;

  [[nodiscard]] static TableAdapterMap defaults() { return Builder{}.with_defaults().build(); }

  [[nodiscard]] std::span<const Entry> entries() const noexcept { return entries_; }

  [[nodiscard]] TableAdapterFn find(host::Key64 key) const noexcept {
    const auto it = std::lower_bound(entries_.begin(), entries_.end(), key.value,
                                     [](const Entry& e, uint64_t k) noexcept { return e.key.value < k; });
    if (it != entries_.end() && it->key == key) return it->fn;
    return nullptr;
  }

 private:
  explicit TableAdapterMap(std::vector<Entry> sorted) : entries_(std::move(sorted)) {}
  std::vector<Entry> entries_;
};

}  // namespace nve::widgets_windows
