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

      const uint32_t root = unwrap_redundant(host::kRootIndex);
      if (is_visible(root)) {
        if (is_plain_column_container(root)) {
          std::vector<uint32_t> kids;
          collect_visible_children(root, kids);
          for (const uint32_t child : kids) {
            if (is_spacer(child)) continue;
            const EmitError e = emit_node(writer, child, 1u, {});
            if (e != EmitError::None) return e;
          }
        } else {
          const EmitError e = emit_node(writer, root, 0u, {});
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
    [[nodiscard]] bool is_visible(uint32_t idx) const noexcept {
      if (!scene_.is_live(idx) || scene_.box_kind(idx) == NVE_BOX_KIND_NONE) return false;
      if (visual_.has(idx) && visual_.at(idx).bits(NVE_TABLE_VISUAL_VISIBILITY) == NVE_VISIBILITY_HIDDEN) {
        return false;
      }
      return true;
    }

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
      const auto kids = scene_.node_children(idx);
      if (!kids) return;
      for (const uint32_t raw_id : *kids) {
        const uint32_t child = host::node_index(raw_id);
        if (!is_visible(child)) continue;
        if (scene_.box_kind(child) == NVE_BOX_KIND_CONTENTS) {
          collect_visible_children(child, out);
        } else {
          out.push_back(child);
        }
      }
    }

    [[nodiscard]] bool has_border(uint32_t idx) const noexcept {
      if (!visual_.has(idx) || visual_.at(idx).f32(NVE_TABLE_VISUAL_BORDER_WIDTH) <= 0.0f) return false;
      if (visual_.at(idx).opt_color(NVE_TABLE_VISUAL_BORDER_COLOR).value_or(host::Rgba{}).a() > 0u) return true;
      if (adaptive_paint_.has(idx)) {
        const host::RowRef ap = adaptive_paint_.at(idx);
        return ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BORDER_SYSTEM) != NVE_SYSTEM_COLOR_NONE ||
               ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_BORDER).has_value();
      }
      return false;
    }

    [[nodiscard]] std::string_view container_style_of(uint32_t idx) const noexcept {
      uint32_t bg_sys = NVE_SYSTEM_COLOR_NONE;
      uint32_t bg_tone = NVE_SEMANTIC_TONE_DEFAULT;
      bool has_dark_bg = false;
      if (adaptive_paint_.has(idx)) {
        const host::RowRef ap = adaptive_paint_.at(idx);
        bg_sys = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BG_SYSTEM);
        bg_tone = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_BG_TONE);
        has_dark_bg = ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_BG).has_value();
      }
      const host::Rgba bg =
          visual_.has(idx) ? visual_.at(idx).opt_color(NVE_TABLE_VISUAL_BACKGROUND).value_or(host::Rgba{})
                           : host::Rgba{};
      return resolve_container_style(bg_sys, bg_tone, has_dark_bg, bg, detail::node_is_accentable(ctx_, idx));
    }

    [[nodiscard]] bool has_visual_card_box(uint32_t idx) const noexcept {
      if (has_border(idx) || detail::node_is_accentable(ctx_, idx)) return true;
      if (visual_.has(idx) && visual_.at(idx).f32(NVE_TABLE_VISUAL_BORDER_RADIUS) > 0.0f) return true;
      return !container_style_of(idx).empty();
    }

    [[nodiscard]] bool is_spacer(uint32_t idx) const noexcept {
      if (find_adapter(idx) != nullptr || text_.has(idx) || image_.has(idx) || link_.has(idx) ||
          widget_action_.has(idx) || has_visual_card_box(idx)) {
        return false;
      }
      if (!layout_.has(idx) || layout_.at(idx).f32(NVE_TABLE_LAYOUT_FLEX_GROW) <= 0.0f) return false;
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      return kids.empty();
    }

    [[nodiscard]] bool is_redundant_wrapper(uint32_t idx) const noexcept {
      if (find_adapter(idx) != nullptr || text_.has(idx) || image_.has(idx) || link_.has(idx) ||
          widget_action_.has(idx) || has_visual_card_box(idx)) {
        return false;
      }
      if (accessibility_.has(idx) &&
          accessibility_.at(idx).opt_u32(NVE_TABLE_ACCESSIBILITY_ROLE).value_or(UINT32_MAX) ==
              NVE_ARIA_ROLE_SEPARATOR) {
        return false;
      }
      return !(layout_.has(idx) && layout_.at(idx).bits(NVE_TABLE_LAYOUT_POSITION) == NVE_POSITION_ABSOLUTE);
    }

    [[nodiscard]] uint32_t unwrap_redundant(uint32_t idx) const {
      uint32_t cur = idx;
      for (uint32_t guard = 0u; guard < 16u; ++guard) {
        if (!is_visible(cur) || !is_redundant_wrapper(cur)) break;
        std::vector<uint32_t> kids;
        collect_visible_children(cur, kids);
        if (kids.size() != 1u) break;
        if (layout_.has(kids[0]) && layout_.at(kids[0]).bits(NVE_TABLE_LAYOUT_POSITION) == NVE_POSITION_ABSOLUTE) {
          break;
        }
        cur = kids[0];
      }
      return cur;
    }

    [[nodiscard]] bool is_plain_column_container(uint32_t idx) const {
      if (!is_redundant_wrapper(idx)) return false;
      if (layout_.has(idx)) {
        const uint32_t dir = layout_.at(idx).bits(NVE_TABLE_LAYOUT_FLEX_DIRECTION);
        if (dir == NVE_FLEX_DIRECTION_ROW || dir == NVE_FLEX_DIRECTION_ROW_REVERSE) return false;
      }
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      if (kids.size() < 2u) return false;
      for (size_t i = 1u; i < kids.size(); ++i) {
        if (!layout_.has(kids[i]) || layout_.at(kids[i]).bits(NVE_TABLE_LAYOUT_POSITION) != NVE_POSITION_ABSOLUTE) {
          return true;
        }
      }
      return false;
    }

    [[nodiscard]] std::string_view extract_label(uint32_t idx) const {
      if (accessibility_.has(idx)) {
        if (const auto al = accessibility_.at(idx).str(NVE_TABLE_ACCESSIBILITY_LABEL, scene_); !al.empty()) return al;
      }
      if (text_.has(idx)) {
        if (const auto t = text_.at(idx).str(NVE_TABLE_TEXT_TEXT, scene_); !t.empty()) return t;
      }
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      for (const uint32_t k : kids) {
        const uint32_t u = unwrap_redundant(k);
        if (text_.has(u)) {
          if (const auto t = text_.at(u).str(NVE_TABLE_TEXT_TEXT, scene_); !t.empty()) return t;
        }
      }
      return {};
    }

    [[nodiscard]] bool is_simple_text_button(uint32_t idx) const {
      if (has_border(idx)) return false;
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      if (kids.empty()) return true;
      if (kids.size() != 1u) return false;
      const uint32_t only = unwrap_redundant(kids[0]);
      return text_.has(only) && find_adapter(only) == nullptr && !image_.has(only);
    }

    void write_container_chrome(JsonWriter& writer, uint32_t idx, std::string_view spacing,
                                std::string_view v_align) {
      const bool bordered = has_border(idx);
      std::string_view style = container_style_of(idx);
      if (bordered && style.empty()) style = "default";
      if (!style.empty()) {
        writer.key("style");
        writer.str(style);
      }
      if (bordered) {
        // Invariant: `showBorder: true` is ALWAYS paired with an explicit `style` above.
        writer.key("showBorder");
        writer.boolean(true);
      }
      if (visual_.has(idx) && visual_.at(idx).f32(NVE_TABLE_VISUAL_BORDER_RADIUS) > 0.0f) {
        writer.key("roundedCorners");
        writer.boolean(true);
      }
      if (!spacing.empty()) {
        writer.key("spacing");
        writer.str(spacing);
      }
      if (!v_align.empty()) {
        writer.key("verticalContentAlignment");
        writer.str(v_align);
      }
    }

    EmitError emit_row_column_set(JsonWriter& writer, uint32_t idx, const std::vector<uint32_t>& kids,
                                  uint32_t depth, std::string_view spacing) {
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
        std::string width_token = "auto";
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
        const EmitError err = emit_node(writer, child, depth + 1u, {});
        if (err != EmitError::None) return err;
        writer.end_array();
        writer.end_object();
      }
      writer.end_array();
      writer.end_object();
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }

    EmitError emit_link_node(JsonWriter& writer, uint32_t idx, uint32_t depth, std::string_view spacing) {
      const std::string_view href = link_.at(idx).str(NVE_TABLE_LINK_HREF, scene_);
      const bool valid_href = detail::is_safe_open_url(href);
      std::vector<uint32_t> kids;
      collect_visible_children(idx, kids);
      const std::string_view label = extract_label(idx);
      if (kids.empty() && !text_.has(idx) && valid_href) {
        return detail::emit_single_action_set(writer, spacing, [&](JsonWriter& w) {
          detail::write_open_url_action(w, label.empty() ? href : label, href);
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
        if (const EmitError e = detail::emit_text_leaf(writer, ctx_, text_, idx, {}); e != EmitError::None) return e;
      }
      for (const uint32_t k : kids) {
        if (const EmitError e = emit_node(writer, k, depth + 1u, {}); e != EmitError::None) return e;
      }
      writer.end_array();
      writer.end_object();
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }

    EmitError emit_action_button_node(JsonWriter& writer, uint32_t idx, uint32_t depth, std::string_view spacing) {
      const bool disabled = interaction_.has(idx) && interaction_.at(idx).boolean(NVE_TABLE_INTERACTION_DISABLED);
      if (!disabled && is_simple_text_button(idx)) {
        const std::string_view label = extract_label(idx);
        return detail::emit_single_action_set(writer, spacing, [&](JsonWriter& w) {
          if (!write_widget_action_execute(w, ctx_, idx, label.empty() ? std::string_view("Action") : label, false,
                                           false)) {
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
        if (!write_widget_action_execute(writer, ctx_, idx, extract_label(idx), false, false)) {
          return writer.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                    : EmitError::InvalidAction;
        }
      }
      writer.key("items");
      writer.begin_array();
      if (text_.has(idx)) {
        if (const EmitError e = detail::emit_text_leaf(writer, ctx_, text_, idx, {}); e != EmitError::None) return e;
      }
      for (const uint32_t k : kids) {
        if (const EmitError e = emit_node(writer, k, depth + 1u, {}); e != EmitError::None) return e;
      }
      writer.end_array();
      writer.end_object();
      return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
    }

    EmitError emit_node(JsonWriter& writer, uint32_t raw_idx, uint32_t depth, std::string_view spacing) {
      const uint32_t idx = unwrap_redundant(raw_idx);
      if (!is_visible(idx)) return EmitError::None;
      if (depth > MAX_WIDGET_TREE_DEPTH) return EmitError::DepthExceeded;

      // 1. Registered adapters (`nve.toggle`, `nve.svg`, `nve.gauge`, `nve.progress`, `nve.date_text`).
      //    `nve.toggle` descendants are unconditionally skipped (never visited or depth-counted).
      if (const BoundAdapter* adapter = find_adapter(idx); adapter != nullptr) {
        const AdapterResult ar = adapter->fn(writer, ctx_, idx);
        if (ar == AdapterResult::Error) {
          return writer.error() == JsonWriteError::CapacityExceeded ? EmitError::PayloadTooLarge
                                                                    : EmitError::AdapterFailed;
        }
        return EmitError::None;
      }
      // 2. Separator, Text, Image, Link, Button leaves.
      if (accessibility_.has(idx) &&
          accessibility_.at(idx).opt_u32(NVE_TABLE_ACCESSIBILITY_ROLE).value_or(UINT32_MAX) ==
              NVE_ARIA_ROLE_SEPARATOR) {
        writer.begin_object();
        writer.key("type");
        writer.str("Container");
        writer.key("separator");
        writer.boolean(true);
        writer.key("items");
        writer.begin_array();
        writer.end_array();
        writer.end_object();
        return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
      }
      if (text_.has(idx) && !widget_action_.has(idx) && !link_.has(idx)) {
        return detail::emit_text_leaf(writer, ctx_, text_, idx, spacing);
      }
      if (image_.has(idx) && !widget_action_.has(idx) && !link_.has(idx)) {
        return detail::emit_image_leaf(writer, ctx_, image_, idx, spacing);
      }
      if (link_.has(idx)) return emit_link_node(writer, idx, depth, spacing);
      if (widget_action_.has(idx)) return emit_action_button_node(writer, idx, depth, spacing);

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
        const uint32_t bg_child = unwrap_redundant(kids[0]);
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
          if (const EmitError e = emit_node(writer, kids[i], depth + 1u, {}); e != EmitError::None) return e;
        }
        writer.end_array();
        writer.end_object();
        return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
      }

      const uint32_t flex_dir =
          layout_.has(idx) ? layout_.at(idx).bits(NVE_TABLE_LAYOUT_FLEX_DIRECTION) : NVE_FLEX_DIRECTION_COLUMN;
      if (flex_dir == NVE_FLEX_DIRECTION_ROW || flex_dir == NVE_FLEX_DIRECTION_ROW_REVERSE) {
        if (!has_visual_card_box(idx)) return emit_row_column_set(writer, idx, kids, depth, spacing);
        writer.begin_object();
        writer.key("type");
        writer.str("Container");
        write_container_chrome(writer, idx, spacing, {});
        writer.key("items");
        writer.begin_array();
        if (const EmitError e = emit_row_column_set(writer, idx, kids, depth, {}); e != EmitError::None) return e;
        writer.end_array();
        writer.end_object();
        return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
      }

      const bool reverse = flex_dir == NVE_FLEX_DIRECTION_COLUMN_REVERSE;
      const uint32_t justify =
          layout_.has(idx) ? layout_.at(idx).bits(NVE_TABLE_LAYOUT_JUSTIFY_CONTENT) : NVE_JUSTIFY_CONTENT_FLEX_START;
      const bool first_spacer = !kids.empty() && is_spacer(reverse ? kids.back() : kids.front());
      const bool last_spacer = !kids.empty() && is_spacer(reverse ? kids.front() : kids.back());
      std::string_view v_align{};
      if ((first_spacer && last_spacer) || justify == NVE_JUSTIFY_CONTENT_CENTER) v_align = "center";
      else if (first_spacer || justify == NVE_JUSTIFY_CONTENT_FLEX_END) v_align = "bottom";

      const std::string_view row_spacing =
          (layout_.has(idx) && layout_.at(idx).length(NVE_TABLE_LAYOUT_ROW_GAP).unit == NVE_LENGTH_POINTS)
              ? map_gap_to_spacing(layout_.at(idx).length(NVE_TABLE_LAYOUT_ROW_GAP).value)
              : std::string_view{};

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
        if (const EmitError e = emit_node(writer, child, depth + 1u, emitted_any ? row_spacing : std::string_view{});
            e != EmitError::None) {
          return e;
        }
        emitted_any = true;
      }
      writer.end_array();
      writer.end_object();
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
