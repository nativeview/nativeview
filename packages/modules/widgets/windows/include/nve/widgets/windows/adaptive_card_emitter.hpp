// Portable `nve::host::SceneReader` -> Windows 11 Adaptive Cards 1.5 JSON emitter.
//
// Lowering rules (`docs/design/widgets.md` §3.1, §3.2 #3, §3.3):
// - Maps `WidgetSize::{Small,Medium,Large}` 1:1 to `WidgetFamily` (`ExtraLarge`/`Accessory*`
//   cleanly rejected by default or degraded when `allow_degraded_family = true`).
// - Dispatches registered module tables (`svg`, `gauge`, `progress`, `date-text`, `toggle`) via an
//   immutable `TableAdapterMap` (`Key64 -> TableAdapterFn`); unconditionally skips `nve.toggle`
//   fallback descendants and NEVER emits `Input.Toggle`.
// - Enforces `MAX_WIDGET_TREE_DEPTH = 8`, `MAX_ADAPTIVE_CARD_BYTES = 24 KiB`, `wrap: true` (unless
//   `WhiteSpace::NoWrap`), explicit `style` paired with every `showBorder: true`, and rejects
//   `ms-appx:///` and inline raw raster bitmaps.
#pragma once

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <nve/generated/nve_tables.generated.h>
#include <nve/host/bound_table.hpp>
#include <nve/host/scene_reader.hpp>
#include <nve/widgets/nve_widgets_tables.generated.h>
#include <nve/widgets/windows/color_map.hpp>
#include <nve/widgets/windows/detail/emitter_helpers.hpp>
#include <nve/widgets/windows/detail/table_adapters.hpp>
#include <nve/widgets/windows/json_writer.hpp>
#include <nve/widgets/windows/widget_codec.hpp>

namespace nve::widgets_windows {

/// Stateless, thread-safe `SceneReader` -> Adaptive Cards 1.5 emitter backed by an immutable
/// `TableAdapterMap`.
class AdaptiveCardEmitter {
 public:
  explicit AdaptiveCardEmitter(TableAdapterMap adapters = TableAdapterMap::defaults())
      : adapters_(std::move(adapters)) {}

  [[nodiscard]] const TableAdapterMap& adapters() const noexcept { return adapters_; }

  [[nodiscard]] EmitResult emit(const host::SceneReader& scene, const ResourceLookupFn& lookup_resource,
                                const EmitOptions& opts = {}) const {
    EmitResult result{};
    if (const auto native_sz = windows_size_from_widget_family(opts.family); native_sz.has_value()) {
      result.resolved_size = *native_sz;
    } else if (opts.allow_degraded_family) {
      result.resolved_size = degraded_windows_size_from_family(opts.family);
      result.degraded_family = true;
    } else {
      result.error = EmitError::UnsupportedFamily;
      return result;
    }

    if (!scene.is_live(host::kRootIndex)) {
      result.error = EmitError::EmptyScene;
      return result;
    }

    Pass pass(scene, lookup_resource, opts, adapters_);
    JsonWriter writer(opts.max_bytes);
    const EmitError err = pass.emit_card(writer);
    if (err != EmitError::None) {
      result.error = err;
      return result;
    }
    if (!writer.finished()) {
      result.error = writer.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                        : EmitError::AdapterFailed;
      return result;
    }
    result.json = writer.take_string();
    return result;
  }

 private:
  struct BoundAdapter {
    host::Key64 key{};
    TableAdapterFn fn = nullptr;
    host::TableReader reader{};
    bool is_toggle = false;
  };

  class Pass {
   public:
    Pass(const host::SceneReader& scene, const ResourceLookupFn& lookup, const EmitOptions& opts,
         const TableAdapterMap& adapters)
        : scene_(scene),
          lookup_(lookup),
          opts_(opts),
          ctx_{scene_, &lookup_, opts_.effective_epoch_s, opts_.is_rtl, opts_.prefer_svg_png_fallback,
               layout_, visual_, typography_, interaction_, accessibility_, adaptive_paint_, widget_style_,
               widget_action_} {
      layout_.bind(scene_, NVE_TABLE_LAYOUT_DESC);
      visual_.bind(scene_, NVE_TABLE_VISUAL_DESC);
      typography_.bind(scene_, NVE_TABLE_TYPOGRAPHY_DESC);
      text_.bind(scene_, NVE_TABLE_TEXT_DESC);
      image_.bind(scene_, NVE_TABLE_IMAGE_DESC);
      link_.bind(scene_, NVE_TABLE_LINK_DESC);
      interaction_.bind(scene_, NVE_TABLE_INTERACTION_DESC);
      accessibility_.bind(scene_, NVE_TABLE_ACCESSIBILITY_DESC);
      adaptive_paint_.bind(scene_, NVE_TABLE_ADAPTIVE_PAINT_DESC);
      widget_style_.bind(scene_, NVE_TABLE_WIDGET_STYLE_DESC);
      widget_action_.bind(scene_, NVE_TABLE_WIDGET_ACTION_DESC);

      bound_adapters_.reserve(adapters.entries().size());
      for (const auto& entry : adapters.entries()) {
        if (const auto tbl = scene_.find_table(entry.key); tbl.has_value()) {
          bound_adapters_.push_back(BoundAdapter{
              entry.key, entry.fn, *tbl, entry.key.value == NVE_TABLE_TOGGLE_KEY});
        }
      }
    }

    EmitError emit_card(JsonWriter& writer) {
      writer.begin_object();
      writer.key("type");
      writer.str("AdaptiveCard");
      writer.key("version");
      writer.str("1.5");
      writer.key("$schema");
      writer.str("http://adaptivecards.io/schemas/adaptive-card.json");
      writer.key("body");
      writer.begin_array();

      InheritedTextStyle root_style{};
      const uint32_t root = unwrap_redundant(host::kRootIndex, root_style);
      if (is_visible(root)) {
        if (is_plain_column_container(root)) {
          std::vector<uint32_t> kids;
          collect_visible_children(root, kids);
          const bool reverse =
              layout_.has(root) && layout_.at(root).bits(NVE_TABLE_LAYOUT_FLEX_DIRECTION) == NVE_FLEX_DIRECTION_COLUMN_REVERSE;
          const std::string_view v_align = column_vertical_align(root, kids, reverse);
          if (!v_align.empty()) {
            bool emitted = false;
            const EmitError e = emit_node(writer, root, 0u, {}, root_style, emitted);
            if (e != EmitError::None) return e;
          } else {
            const InheritedTextStyle child_style = detail::merge_text_style(ctx_, root, root_style);
            const std::string_view row_spacing = column_row_spacing(root);
            bool emitted_any = false;
            for (size_t i = 0u; i < kids.size(); ++i) {
              const uint32_t child = kids[reverse ? (kids.size() - 1u - i) : i];
              if (is_spacer(child)) continue;
              bool child_emitted = false;
              const EmitError e =
                  emit_node(writer, child, 1u, emitted_any ? row_spacing : std::string_view{}, child_style, child_emitted);
              if (e != EmitError::None) return e;
              if (child_emitted) emitted_any = true;
            }
          }
        } else {
          bool emitted = false;
          const EmitError e = emit_node(writer, root, 0u, {}, root_style, emitted);
          if (e != EmitError::None) return e;
        }
      }

      writer.end_array();
      writer.end_object();
      if (!writer.ok()) {
        return writer.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                  : EmitError::AdapterFailed;
      }
      return EmitError::None;
    }

   private:
    [[nodiscard]] bool is_visible(uint32_t idx) const noexcept { return detail::node_is_visible(scene_, visual_, idx); }

    [[nodiscard]] const BoundAdapter* find_adapter(uint32_t idx) const noexcept {
      for (const BoundAdapter& a : bound_adapters_) {
        if (a.is_toggle && a.reader.row_of_node(idx).has_value()) return &a;
      }
      for (const BoundAdapter& a : bound_adapters_) {
        if (!a.is_toggle && a.reader.row_of_node(idx).has_value()) return &a;
      }
      return nullptr;
    }

    void collect_visible_children(uint32_t idx, std::vector<uint32_t>& out) const {
      detail::collect_visible_children_in_scene(scene_, visual_, idx, out);
    }

    [[nodiscard]] bool has_border(uint32_t idx) const noexcept {
      return detail::node_has_border(visual_, adaptive_paint_, idx);
    }

    [[nodiscard]] bool has_visual_card_box(uint32_t idx) const noexcept {
      return detail::node_has_visual_card_box(ctx_, idx);
    }

    [[nodiscard]] bool is_spacer(uint32_t idx) const noexcept {
      if (find_adapter(idx) != nullptr || text_.has(idx) || image_.has(idx) || link_.has(idx) ||
          widget_action_.has(idx) || has_visual_card_box(idx)) {
        return false;
      }
      if (!layout_.has(idx) || layout_.at(idx).f32(NVE_TABLE_LAYOUT_FLEX_GROW) <= 0.0f) return false;
      uint32_t first = 0u;
      return detail::probe_visible_children_in_scene(scene_, visual_, idx, first) == 0u;
    }

    [[nodiscard]] bool is_redundant_wrapper(uint32_t idx) const noexcept {
      if (find_adapter(idx) != nullptr || text_.has(idx) || image_.has(idx) || link_.has(idx) ||
          widget_action_.has(idx) || has_visual_card_box(idx) || detail::node_is_separator(accessibility_, idx)) {
        return false;
      }
      return !(layout_.has(idx) && layout_.at(idx).bits(NVE_TABLE_LAYOUT_POSITION) == NVE_POSITION_ABSOLUTE);
    }

    [[nodiscard]] uint32_t unwrap_redundant(uint32_t idx, InheritedTextStyle& style) const noexcept {
      uint32_t cur = idx;
      for (uint32_t guard = 0u; guard < 16u; ++guard) {
        if (!is_visible(cur) || !is_redundant_wrapper(cur)) break;
        uint32_t only = 0u;
        if (detail::probe_visible_children_in_scene(scene_, visual_, cur, only) != 1u) break;
        if (layout_.has(only) && layout_.at(only).bits(NVE_TABLE_LAYOUT_POSITION) == NVE_POSITION_ABSOLUTE) {
          break;
        }
        style = detail::merge_text_style(ctx_, cur, style);
        cur = only;
      }
      return cur;
    }

    /// Returns `true` iff `idx` and its visible descendants form a pure inline text subtree (e.g.
    /// Dioxus `rsx! { text { "Hello ", "{name}" } }`), appending all text segments into `out`.
    [[nodiscard]] bool collect_pure_inline_text(uint32_t idx, std::string& out, uint32_t guard = 0u) const {
      if (guard >= 12u || !is_visible(idx)) return false;
      if (find_adapter(idx) != nullptr || image_.has(idx) || link_.has(idx) || widget_action_.has(idx) ||
          detail::node_is_separator(accessibility_, idx)) {
        return false;
      }
      if (guard > 0u && has_visual_card_box(idx)) return false;
      bool any_text = false;
      if (text_.has(idx)) {
        out.append(text_.at(idx).str(NVE_TABLE_TEXT_TEXT, scene_));
        any_text = true;
      }
      const auto kids = scene_.node_children(idx);
      if (kids && !kids->empty()) {
        for (const uint32_t raw_id : *kids) {
          const uint32_t child = host::node_index(raw_id);
          if (!is_visible(child)) continue;
          if (layout_.has(child) && layout_.at(child).bits(NVE_TABLE_LAYOUT_POSITION) == NVE_POSITION_ABSOLUTE) {
            return false;
          }
          if (!collect_pure_inline_text(child, out, guard + 1u)) return false;
          any_text = true;
        }
      }
      return any_text;
    }

    [[nodiscard]] bool is_plain_column_container(uint32_t idx) const {
      if (!is_redundant_wrapper(idx)) return false;
      if (layout_.has(idx)) {
        const uint32_t dir = layout_.at(idx).bits(NVE_TABLE_LAYOUT_FLEX_DIRECTION);
        if (dir == NVE_FLEX_DIRECTION_ROW || dir == NVE_FLEX_DIRECTION_ROW_REVERSE) return false;
      }
      uint32_t first = 0u;
      if (detail::probe_visible_children_in_scene(scene_, visual_, idx, first) < 2u) return false;
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      for (size_t i = 1u; i < kids.size(); ++i) {
        if (!layout_.has(kids[i]) || layout_.at(kids[i]).bits(NVE_TABLE_LAYOUT_POSITION) != NVE_POSITION_ABSOLUTE) {
          return true;
        }
      }
      return false;
    }

    [[nodiscard]] std::string_view column_row_spacing(uint32_t idx) const noexcept {
      return detail::column_row_spacing_for(layout_, idx);
    }

    [[nodiscard]] std::string_view column_vertical_align(uint32_t idx, const std::vector<uint32_t>& kids,
                                                         bool reverse) const noexcept {
      const uint32_t justify =
          layout_.has(idx) ? layout_.at(idx).bits(NVE_TABLE_LAYOUT_JUSTIFY_CONTENT) : NVE_JUSTIFY_CONTENT_FLEX_START;
      const bool first_spacer = !kids.empty() && is_spacer(reverse ? kids.back() : kids.front());
      const bool last_spacer = !kids.empty() && is_spacer(reverse ? kids.front() : kids.back());
      if ((first_spacer && last_spacer) || justify == NVE_JUSTIFY_CONTENT_CENTER) return "center";
      if (first_spacer || justify == NVE_JUSTIFY_CONTENT_FLEX_END) return "bottom";
      return {};
    }

    [[nodiscard]] std::string extract_label(uint32_t idx) const {
      if (accessibility_.has(idx)) {
        if (const auto al = accessibility_.at(idx).str(NVE_TABLE_ACCESSIBILITY_LABEL, scene_); !al.empty()) {
          return std::string(al);
        }
      }
      std::string collected;
      detail::append_descendant_text_in_scene(scene_, visual_, text_, idx, collected);
      return collected;
    }

    [[nodiscard]] bool is_simple_text_button(uint32_t idx) const {
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      if (kids.empty()) return true;
      std::string probe;
      for (const uint32_t k : kids) {
        if (!collect_pure_inline_text(k, probe)) return false;
      }
      return true;
    }

    void write_container_chrome(JsonWriter& writer, uint32_t idx, std::string_view spacing,
                                std::string_view v_align) {
      detail::write_container_chrome_fields(writer, ctx_, idx, spacing, v_align);
    }

    EmitError emit_row_column_set(JsonWriter& writer, uint32_t idx, const std::vector<uint32_t>& kids,
                                  uint32_t depth, std::string_view spacing, const InheritedTextStyle& style) {
      const host::RowRef lr = layout_.at(idx);
      const uint32_t align_items = lr.bits(NVE_TABLE_LAYOUT_ALIGN_ITEMS);
      const uint32_t justify = lr.bits(NVE_TABLE_LAYOUT_JUSTIFY_CONTENT);
      const bool reverse = lr.bits(NVE_TABLE_LAYOUT_FLEX_DIRECTION) == NVE_FLEX_DIRECTION_ROW_REVERSE;
      const host::LengthValue col_gap = lr.length(NVE_TABLE_LAYOUT_COLUMN_GAP);
      const std::string_view col_spacing =
          col_gap.unit == NVE_LENGTH_POINTS ? map_gap_to_spacing(col_gap.value) : std::string_view{};
      const std::string_view v_align = align_items == NVE_ALIGN_ITEMS_CENTER     ? std::string_view("center")
                                       : align_items == NVE_ALIGN_ITEMS_FLEX_END ? std::string_view("bottom")
                                                                                 : std::string_view{};
      bool has_explicit_spacer = false;
      for (const uint32_t c : kids) {
        if (is_spacer(c)) has_explicit_spacer = true;
      }

      writer.begin_object();
      writer.key("type");
      writer.str("ColumnSet");
      if (!spacing.empty()) {
        writer.key("spacing");
        writer.str(spacing);
      }
      writer.key("columns");
      writer.begin_array();

      const bool distribute_evenly =
          !has_explicit_spacer &&
          (justify == NVE_JUSTIFY_CONTENT_SPACE_AROUND || justify == NVE_JUSTIFY_CONTENT_SPACE_EVENLY);
      const bool center_row = !has_explicit_spacer && justify == NVE_JUSTIFY_CONTENT_CENTER;

      if (center_row) {
        detail::write_stretch_spacer_column(writer, {});
      }

      for (size_t i = 0u; i < kids.size(); ++i) {
        const uint32_t child = kids[reverse ? (kids.size() - 1u - i) : i];
        if (i > 0u && justify == NVE_JUSTIFY_CONTENT_SPACE_BETWEEN && !has_explicit_spacer) {
          detail::write_stretch_spacer_column(writer, {});
        }
        const std::string_view item_spacing = i > 0u ? col_spacing : std::string_view{};
        if (is_spacer(child)) {
          detail::write_stretch_spacer_column(writer, item_spacing);
          continue;
        }
        writer.begin_object();
        writer.key("type");
        writer.str("Column");
        if (!item_spacing.empty()) {
          writer.key("spacing");
          writer.str(item_spacing);
        }
        std::string width_token = distribute_evenly ? "stretch" : "auto";
        if (layout_.has(child)) {
          const host::RowRef clr = layout_.at(child);
          if (clr.f32(NVE_TABLE_LAYOUT_FLEX_GROW) > 0.0f) {
            width_token = "stretch";
          } else {
            const host::LengthValue cw = clr.length(NVE_TABLE_LAYOUT_WIDTH);
            if (cw.unit == NVE_LENGTH_POINTS && cw.value > 0.0f) width_token = detail::format_px_token(cw.value);
          }
        }
        writer.key("width");
        writer.str(width_token);
        if (!v_align.empty()) {
          writer.key("verticalContentAlignment");
          writer.str(v_align);
        }
        writer.key("items");
        writer.begin_array();
        bool child_emitted = false;
        const EmitError err = emit_node(writer, child, depth + 1u, {}, style, child_emitted);
        if (err != EmitError::None) return err;
        writer.end_array();
        writer.end_object();
      }
      if (center_row) {
        detail::write_stretch_spacer_column(writer, {});
      }
      writer.end_array();
      writer.end_object();
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }

    EmitError emit_link_node(JsonWriter& writer, uint32_t idx, uint32_t depth, std::string_view spacing,
                             const InheritedTextStyle& style) {
      const std::string_view href = link_.at(idx).str(NVE_TABLE_LINK_HREF, scene_);
      const bool valid_href = detail::is_safe_open_url(href);
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      const std::string label = extract_label(idx);
      if (kids.empty() && !text_.has(idx) && valid_href) {
        return detail::emit_single_action_set(writer, spacing, [&](JsonWriter& w) {
          detail::write_open_url_action(w, label.empty() ? href : std::string_view(label), href);
          return EmitError::None;
        });
      }
      writer.begin_object();
      writer.key("type");
      writer.str("Container");
      write_container_chrome(writer, idx, spacing, {});
      if (valid_href) {
        writer.key("selectAction");
        detail::write_open_url_action(writer, label, href);
      }
      writer.key("items");
      writer.begin_array();
      if (text_.has(idx)) {
        if (const EmitError e = detail::emit_text_leaf(writer, ctx_, text_, idx, style, {}); e != EmitError::None) {
          return e;
        }
      }
      for (const uint32_t k : kids) {
        bool child_emitted = false;
        if (const EmitError e = emit_node(writer, k, depth + 1u, {}, style, child_emitted); e != EmitError::None) {
          return e;
        }
      }
      writer.end_array();
      writer.end_object();
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }

    EmitError emit_action_button_node(JsonWriter& writer, uint32_t idx, uint32_t depth, std::string_view spacing,
                                      const InheritedTextStyle& style) {
      const bool disabled = interaction_.has(idx) && interaction_.at(idx).boolean(NVE_TABLE_INTERACTION_DISABLED);
      const std::string label = extract_label(idx);
      if (!disabled && is_simple_text_button(idx)) {
        const std::string_view bg_style = detail::node_container_style(ctx_, idx);
        const std::string_view action_style = bg_style == "accent"      ? std::string_view("positive")
                                              : bg_style == "attention" ? std::string_view("destructive")
                                                                        : std::string_view{};
        return detail::emit_single_action_set(writer, spacing, [&](JsonWriter& w) {
          if (!write_widget_action_execute(w, ctx_, idx, label.empty() ? std::string_view("Action") : std::string_view(label),
                                           false, false, action_style)) {
            return w.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                 : EmitError::InvalidAction;
          }
          return EmitError::None;
        });
      }
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      writer.begin_object();
      writer.key("type");
      writer.str("Container");
      write_container_chrome(writer, idx, spacing, {});
      if (!disabled) {
        writer.key("selectAction");
        if (!write_widget_action_execute(writer, ctx_, idx, label, false, false)) {
          return writer.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                    : EmitError::InvalidAction;
        }
      }
      writer.key("items");
      writer.begin_array();
      if (text_.has(idx)) {
        if (const EmitError e = detail::emit_text_leaf(writer, ctx_, text_, idx, style, {}); e != EmitError::None) {
          return e;
        }
      }
      for (const uint32_t k : kids) {
        bool child_emitted = false;
        if (const EmitError e = emit_node(writer, k, depth + 1u, {}, style, child_emitted); e != EmitError::None) {
          return e;
        }
      }
      writer.end_array();
      writer.end_object();
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }

    EmitError emit_node(JsonWriter& writer, uint32_t raw_idx, uint32_t depth, std::string_view spacing,
                        const InheritedTextStyle& parent_style, bool& emitted_out) {
      emitted_out = false;
      InheritedTextStyle inherited = parent_style;
      const uint32_t idx = unwrap_redundant(raw_idx, inherited);
      if (!is_visible(idx)) return EmitError::None;
      if (depth > MAX_WIDGET_TREE_DEPTH) return EmitError::DepthExceeded;

      // 1. Registered adapters (`nve.toggle`, `nve.svg`, `nve.gauge`, `nve.progress`, `nve.date_text`).
      //    `nve.toggle` descendants are unconditionally skipped (never visited or depth-counted).
      if (const BoundAdapter* adapter = find_adapter(idx); adapter != nullptr) {
        const InheritedTextStyle* prev = ctx_.inherited_text;
        ctx_.inherited_text = &inherited;
        const AdapterResult ar = adapter->fn(writer, ctx_, idx, spacing);
        ctx_.inherited_text = prev;
        if (ar == AdapterResult::Error) {
          return writer.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                    : EmitError::AdapterFailed;
        }
        emitted_out = (ar == AdapterResult::Emitted);
        return EmitError::None;
      }

      const InheritedTextStyle eff_style = detail::merge_text_style(ctx_, idx, inherited);

      // 2. Separator, Text (direct or inline `<text>` subtree), Image, Link, Button leaves.
      if (detail::node_is_separator(accessibility_, idx)) {
        emitted_out = true;
        return detail::emit_separator_leaf(writer, spacing);
      }
      if (text_.has(idx) && !widget_action_.has(idx) && !link_.has(idx)) {
        std::string_view txt = text_.at(idx).str(NVE_TABLE_TEXT_TEXT, scene_);
        std::string inline_text;
        if (txt.empty() && collect_pure_inline_text(idx, inline_text)) txt = inline_text;
        emitted_out = true;
        return detail::emit_text_block(writer, ctx_, txt, eff_style, spacing);
      }
      if (image_.has(idx) && !widget_action_.has(idx) && !link_.has(idx)) {
        emitted_out = true;
        return detail::emit_image_leaf(writer, ctx_, image_, idx, spacing);
      }
      if (link_.has(idx)) {
        emitted_out = true;
        return emit_link_node(writer, idx, depth, spacing, eff_style);
      }
      if (widget_action_.has(idx)) {
        emitted_out = true;
        return emit_action_button_node(writer, idx, depth, spacing, eff_style);
      }

      // Collapse pure multi-child inline text containers (e.g. Dioxus `rsx! { text { "A", "B" } }`)
      // when they have no box chrome and no explicit Row/Col layout direction.
      if (!has_visual_card_box(idx) && !layout_.has(idx)) {
        std::string inline_text;
        if (collect_pure_inline_text(idx, inline_text)) {
          emitted_out = true;
          return detail::emit_text_block(writer, ctx_, inline_text, eff_style, spacing);
        }
      }

      // 3. Layout containers: ZStack, Row, Col/Card (`WIDGET_STYLE_PRIVACY_SENSITIVE` = explicit no-op).
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);

      bool is_zstack = kids.size() >= 2u;
      for (size_t i = 1u; i < kids.size() && is_zstack; ++i) {
        if (!layout_.has(kids[i]) || layout_.at(kids[i]).bits(NVE_TABLE_LAYOUT_POSITION) != NVE_POSITION_ABSOLUTE) {
          is_zstack = false;
        }
      }
      if (is_zstack) {
        InheritedTextStyle bg_style = eff_style;
        const uint32_t bg_child = unwrap_redundant(kids[0], bg_style);
        const bool child0_is_img = image_.has(bg_child) && find_adapter(bg_child) == nullptr;
        std::string_view bg_url;
        if (child0_is_img) {
          if (const EmitError e = detail::resolve_image_url(ctx_, image_, bg_child, bg_url); e != EmitError::None) {
            return e;
          }
        }
        writer.begin_object();
        writer.key("type");
        writer.str("Container");
        write_container_chrome(writer, idx, spacing, {});
        if (child0_is_img) {
          writer.key("backgroundImage");
          writer.begin_object();
          writer.key("url");
          writer.str(bg_url);
          writer.key("fillMode");
          writer.str("cover");
          writer.end_object();
        }
        writer.key("items");
        writer.begin_array();
        for (size_t i = child0_is_img ? 1u : 0u; i < kids.size(); ++i) {
          bool child_emitted = false;
          if (const EmitError e = emit_node(writer, kids[i], depth + 1u, {}, eff_style, child_emitted);
              e != EmitError::None) {
            return e;
          }
        }
        writer.end_array();
        writer.end_object();
        emitted_out = true;
        return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
      }

      const uint32_t flex_dir =
          layout_.has(idx) ? layout_.at(idx).bits(NVE_TABLE_LAYOUT_FLEX_DIRECTION) : NVE_FLEX_DIRECTION_COLUMN;
      if (flex_dir == NVE_FLEX_DIRECTION_ROW || flex_dir == NVE_FLEX_DIRECTION_ROW_REVERSE) {
        emitted_out = true;
        if (!has_visual_card_box(idx)) return emit_row_column_set(writer, idx, kids, depth, spacing, eff_style);
        writer.begin_object();
        writer.key("type");
        writer.str("Container");
        write_container_chrome(writer, idx, spacing, {});
        writer.key("items");
        writer.begin_array();
        if (const EmitError e = emit_row_column_set(writer, idx, kids, depth, {}, eff_style); e != EmitError::None) {
          return e;
        }
        writer.end_array();
        writer.end_object();
        return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
      }

      const bool reverse = flex_dir == NVE_FLEX_DIRECTION_COLUMN_REVERSE;
      const std::string_view v_align = column_vertical_align(idx, kids, reverse);
      const std::string_view row_spacing = column_row_spacing(idx);

      writer.begin_object();
      writer.key("type");
      writer.str("Container");
      write_container_chrome(writer, idx, spacing, v_align);
      writer.key("items");
      writer.begin_array();
      bool emitted_any = false;
      for (size_t i = 0u; i < kids.size(); ++i) {
        const uint32_t child = kids[reverse ? (kids.size() - 1u - i) : i];
        if (is_spacer(child)) continue;
        bool child_emitted = false;
        if (const EmitError e =
                emit_node(writer, child, depth + 1u, emitted_any ? row_spacing : std::string_view{}, eff_style,
                          child_emitted);
            e != EmitError::None) {
          return e;
        }
        if (child_emitted) emitted_any = true;
      }
      writer.end_array();
      writer.end_object();
      emitted_out = true;
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }
    const host::SceneReader& scene_;
    const ResourceLookupFn& lookup_;
    const EmitOptions& opts_;
    host::BoundTable layout_;
    host::BoundTable visual_;
    host::BoundTable typography_;
    host::BoundTable text_;
    host::BoundTable image_;
    host::BoundTable link_;
    host::BoundTable interaction_;
    host::BoundTable accessibility_;
    host::BoundTable adaptive_paint_;
    host::BoundTable widget_style_;
    host::BoundTable widget_action_;
    TableEmitContext ctx_;
    std::vector<BoundAdapter> bound_adapters_;
  };
  TableAdapterMap adapters_;
};
}  // namespace nve::widgets_windows
