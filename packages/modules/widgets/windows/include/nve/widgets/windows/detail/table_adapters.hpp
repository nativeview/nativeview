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
using TableAdapterFn = AdapterResult (*)(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index);

/// Emits a canonical AC 1.5 `Action.Execute` object for a node carrying `nve.widget.action`:
///   `{ type: "Action.Execute", verb: "nve.action", associatedInputs: "none",
///      data: { actionId, schemaHash, payloadB64, hasToggleValue, toggleValue } }`
[[nodiscard]] inline bool write_widget_action_execute(JsonWriter& writer, const TableEmitContext& ctx,
                                                      uint32_t node_index, std::string_view title,
                                                      bool has_toggle_value, bool toggle_value) {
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
  });
  return writer.ok();
}

namespace detail {

[[nodiscard]] inline bool node_is_accentable(const TableEmitContext& ctx, uint32_t node_index) noexcept {
  if (!ctx.widget_style.has(node_index)) return false;
  return (ctx.widget_style.at(node_index).bits(NVE_TABLE_WIDGET_STYLE_STYLE_FLAGS) & WIDGET_STYLE_ACCENTABLE) != 0u;
}

[[nodiscard]] inline std::string_view resolve_fill_style_for_node(const TableEmitContext& ctx,
                                                                  uint32_t node_index) noexcept {
  const bool accentable = node_is_accentable(ctx, node_index);
  uint32_t bg_sys = NVE_SYSTEM_COLOR_NONE;
  uint32_t bg_tone = NVE_SEMANTIC_TONE_DEFAULT;
  bool has_dark_bg = false;
  if (ctx.adaptive_paint.has(node_index)) {
    const host::RowRef ap = ctx.adaptive_paint.at(node_index);
    bg_sys = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BG_SYSTEM);
    bg_tone = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BG_TONE);
    has_dark_bg = ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_BG).has_value();
  }
  const host::Rgba bg =
      ctx.visual.has(node_index) ? ctx.visual.at(node_index).opt_color(NVE_TABLE_VISUAL_BACKGROUND).value_or(host::Rgba{})
                                 : host::Rgba{};
  const std::string_view style = resolve_container_style(bg_sys, bg_tone, has_dark_bg, bg, accentable);
  return style.empty() || style == "default" ? std::string_view("accent") : style;
}

inline AdapterResult default_svg_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index) {
  svg::SvgTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  const svg::SvgData data = table.at(node_index);
  if (data.picture == 0u) return AdapterResult::Skipped;
  const auto res = ctx.find_resource(data.picture);
  if (!res || res->kind != svg::kSvgPictureKind.value) return AdapterResult::Skipped;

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
  if (!svg::windows::write_adaptive_card_image(writer, table, node_index, res->bytes, opts)) {
    return AdapterResult::Skipped;
  }
  return writer.ok() ? AdapterResult::Emitted : AdapterResult::Error;
}

inline AdapterResult default_gauge_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index) {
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
  gauge::windows::write_adaptive_card_gauge(writer, ctx.scene, table, node_index, opts);
  return writer.ok() ? AdapterResult::Emitted : AdapterResult::Error;
}

inline AdapterResult default_progress_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index) {
  progress::windows::ProgressTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  progress::windows::ProgressEmitOptions opts{};
  opts.fill_style = resolve_fill_style_for_node(ctx, node_index);
  if (ctx.accessibility.has(node_index)) {
    opts.accessible_label = ctx.accessibility.at(node_index).str(NVE_TABLE_ACCESSIBILITY_LABEL, ctx.scene);
  }
  progress::windows::write_adaptive_card_progress(writer, table, node_index, ctx.effective_epoch_s, opts);
  return writer.ok() ? AdapterResult::Emitted : AdapterResult::Error;
}

inline AdapterResult default_date_text_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index) {
  date_text::windows::DateTextTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  date_text::windows::DateTextEmitOptions opts{};
  bool has_explicit_color = false;
  host::Rgba explicit_color{};
  if (ctx.typography.has(node_index)) {
    const host::RowRef tr = ctx.typography.at(node_index);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_SIZE)) {
      opts.font_size_px = tr.f32(NVE_TABLE_TYPOGRAPHY_FONT_SIZE);
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
      opts.font_weight = static_cast<uint16_t>(tr.bits(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT));
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE)) {
      opts.wrap = tr.bits(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE) != NVE_WHITE_SPACE_NO_WRAP;
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN)) {
      opts.horizontal_alignment = map_text_align(tr.bits(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN), ctx.is_rtl);
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_COLOR)) {
      has_explicit_color = true;
      explicit_color = tr.opt_color(NVE_TABLE_TYPOGRAPHY_COLOR).value_or(host::Rgba{});
    }
  }
  uint32_t fg_sys = NVE_SYSTEM_COLOR_NONE;
  uint32_t fg_tone = NVE_SEMANTIC_TONE_DEFAULT;
  bool has_dark_fg = false;
  if (ctx.adaptive_paint.has(node_index)) {
    const host::RowRef ap = ctx.adaptive_paint.at(node_index);
    fg_sys = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_FG_SYSTEM);
    fg_tone = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_FG_TONE);
    has_dark_fg = ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_FG).has_value();
  }
  const ResolvedTextColor resolved =
      resolve_text_color(fg_sys, fg_tone, has_dark_fg,
                         has_explicit_color ? std::optional(explicit_color) : std::nullopt,
                         node_is_accentable(ctx, node_index));
  opts.color = resolved.color;
  opts.is_subtle = resolved.is_subtle;
  date_text::windows::write_adaptive_card_date_text(writer, ctx.scene, table, node_index, ctx.effective_epoch_s, opts);
  return writer.ok() ? AdapterResult::Emitted : AdapterResult::Error;
}

inline AdapterResult default_toggle_adapter(JsonWriter& writer, const TableEmitContext& ctx, uint32_t node_index) {
  toggle::windows::ToggleTable table;
  table.bind(ctx.scene);
  if (!table.has(node_index)) return AdapterResult::Skipped;
  toggle::windows::ToggleData data = table.at(ctx.scene, node_index);
  if (ctx.interaction.has(node_index) && ctx.interaction.at(node_index).boolean(NVE_TABLE_INTERACTION_DISABLED)) {
    data.disabled = true;
  }
  toggle::windows::ToggleEmitOptions opts{};
  if (node_is_accentable(ctx, node_index)) opts.checked_style = "accent";

  const bool has_action = !data.disabled && ctx.widget_action.has(node_index);
  bool action_ok = true;
  if (has_action) {
    toggle::windows::write_adaptive_card_toggle(writer, data, opts, [&](JsonWriter& w, bool next_checked) {
      action_ok = write_widget_action_execute(w, ctx, node_index, data.label, true, next_checked);
    });
  } else {
    toggle::windows::write_adaptive_card_toggle(writer, data, opts);
  }
  return (action_ok && writer.ok()) ? AdapterResult::Emitted : AdapterResult::Error;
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
