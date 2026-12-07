// Shared types, image/link validation, and leaf element emitters (`TextBlock`, `Image`) for
// `AdaptiveCardEmitter`.
#pragma once

#include <algorithm>
#include <charconv>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include <nv/adaptive_paint/nv_adaptive_paint_tables.generated.h>
#include <nv/generated/nv_tables.generated.h>
#include <nv/host/bound_table.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/image/source.hpp>
#include <nv/media_fit/nv_media_fit_values.generated.h>
#include <nv/widgets/windows/color_map.hpp>
#include <nv/widgets/windows/detail/table_adapters.hpp>
#include <nv/widgets/windows/json_writer.hpp>
#include <nv/widgets/windows/codec.hpp>

namespace nv::widgets_windows {

/// Cross-platform hard widget tree depth cap (`0` = root, `8` = deepest allowed descendant).
inline constexpr uint32_t MAX_WIDGET_TREE_DEPTH = 8u;
/// Maximum allowed byte length of an inline SVG data-URI on `nv.image` (`8 KiB`).
inline constexpr size_t MAX_IMAGE_DATA_URI_BYTES = 8192u;

/// Error returned by `AdaptiveCardEmitter::emit`.
enum class EmitError : uint8_t {
  None = 0u,
  UnsupportedFamily = 1u,
  EmptyScene = 2u,
  DepthExceeded = 3u,
  PayloadTooLarge = 4u,
  ForbiddenImageUri = 5u,
  InlineRasterForbidden = 6u,
  ImageUriTooLarge = 7u,
  AdapterFailed = 8u,
  InvalidAction = 9u,
};

/// Options controlling one `SceneReader` -> Adaptive Cards 1.5 lowering pass.
struct EmitOptions {
  WidgetFamily family = WidgetFamily::SystemMedium;
  int64_t effective_epoch_s = 0;
  bool is_rtl = false;
  bool prefer_svg_png_fallback = false;
  /// When `false` (default), rejects `ExtraLarge`/`Accessory*`/`LiveActivity*` with
  /// `EmitError::UnsupportedFamily`; when `true`, degrades them to `Large`/`Small`.
  bool allow_degraded_family = false;
  size_t max_bytes = MAX_ADAPTIVE_CARD_BYTES;
};

/// Result of one `AdaptiveCardEmitter::emit` pass.
struct EmitResult {
  EmitError error = EmitError::None;
  WindowsWidgetSize resolved_size = WindowsWidgetSize::Medium;
  bool degraded_family = false;
  std::string json{};

  [[nodiscard]] bool ok() const noexcept { return error == EmitError::None; }
};

namespace detail {

[[nodiscard]] inline bool ascii_starts_with_ci(std::string_view haystack, std::string_view prefix) noexcept {
  if (haystack.size() < prefix.size()) return false;
  for (size_t i = 0u; i < prefix.size(); ++i) {
    unsigned char a = static_cast<unsigned char>(haystack[i]);
    unsigned char b = static_cast<unsigned char>(prefix[i]);
    if (a >= 'A' && a <= 'Z') a = static_cast<unsigned char>(a + ('a' - 'A'));
    if (b >= 'A' && b <= 'Z') b = static_cast<unsigned char>(b + ('a' - 'A'));
    if (a != b) return false;
  }
  return true;
}

[[nodiscard]] inline std::string_view trim_ascii_start(std::string_view sv) noexcept {
  while (!sv.empty() && (sv.front() == ' ' || sv.front() == '\t' || sv.front() == '\r' || sv.front() == '\n')) {
    sv.remove_prefix(1u);
  }
  return sv;
}

[[nodiscard]] inline std::string format_px_token(float px) {
  const float clamped = std::clamp(std::isfinite(px) ? px : 1.0f, 1.0f, 4096.0f);
  const int64_t rounded = static_cast<int64_t>(std::lround(clamped));
  char buf[24]{};
  const auto r = std::to_chars(buf, buf + sizeof(buf), rounded);
  std::string out(buf, static_cast<size_t>(r.ptr - buf));
  out.append("px");
  return out;
}

/// Validates an `nv.image` `ImageSource` against Windows Widgets Board rules:
/// - Rejects `EncodedBytes` and raster `data:image/*` (`InlineRasterForbidden`)
/// - Rejects `ms-appx:///` and non-https schemes (`ForbiddenImageUri`)
/// - Permits `https://...` or `data:image/svg+xml...` strictly `< 8 KiB`
[[nodiscard]] inline EmitError validate_image_source(const nv::image::ImageSource& src, std::string_view& out_url) noexcept {
  if (src.is_encoded_bytes()) return EmitError::InlineRasterForbidden;
  const std::string_view trimmed = trim_ascii_start(src.url);
  if (trimmed.empty()) return EmitError::ForbiddenImageUri;
  if (ascii_starts_with_ci(trimmed, "ms-appx:") || ascii_starts_with_ci(trimmed, "ms-appx-web:")) {
    return EmitError::ForbiddenImageUri;
  }
  if (ascii_starts_with_ci(trimmed, "https://")) {
    if (trimmed.size() <= 8u) return EmitError::ForbiddenImageUri;
    out_url = trimmed;
    return EmitError::None;
  }
  if (ascii_starts_with_ci(trimmed, "data:image/svg+xml")) {
    if (trimmed.size() >= MAX_IMAGE_DATA_URI_BYTES) return EmitError::ImageUriTooLarge;
    out_url = trimmed;
    return EmitError::None;
  }
  if (ascii_starts_with_ci(trimmed, "data:image/")) {
    return EmitError::InlineRasterForbidden;
  }
  return EmitError::ForbiddenImageUri;
}

[[nodiscard]] inline bool is_safe_open_url(std::string_view url) noexcept {
  const std::string_view trimmed = trim_ascii_start(url);
  if (trimmed.empty()) return false;
  if (ascii_starts_with_ci(trimmed, "ms-appx:") || ascii_starts_with_ci(trimmed, "ms-appx-web:") ||
      ascii_starts_with_ci(trimmed, "javascript:") || ascii_starts_with_ci(trimmed, "data:")) {
    return false;
  }
  const size_t colon = trimmed.find(':');
  return colon != std::string_view::npos && colon > 0u;
}

/// Resolves and validates an `nv.image` node's URL from `ctx`.
[[nodiscard]] inline EmitError resolve_image_url(const TableEmitContext& ctx, const host::BoundTable& image_tbl,
                                                 uint32_t idx, std::string_view& out_url) {
  const uint32_t res_id = image_tbl.at(idx).bits(NV_TABLE_IMAGE_SRC);
  const auto res = ctx.find_resource(res_id);
  if (!res || res->kind != nv::image::kImageSrcKind.value) return EmitError::ForbiddenImageUri;
  const auto decoded = nv::image::decode_image_src(res->bytes);
  if (!decoded) return EmitError::ForbiddenImageUri;
  return validate_image_source(*decoded, out_url);
}

/// Emits an AC 1.5 `TextBlock` for `content` styled with `eff` (`wrap: true` unless
/// `WhiteSpace::NoWrap`, deterministic px/weight buckets, and `SystemColor` -> `SemanticTone` ->
/// stock Light token -> fixed RGBA precedence).
[[nodiscard]] inline EmitError emit_text_block(JsonWriter& writer, const TableEmitContext& ctx,
                                               std::string_view content, const InheritedTextStyle& eff,
                                               std::string_view spacing) {
  const bool wrap = eff.wrap.value_or(true);
  const std::string_view align = eff.text_align.has_value() ? map_text_align(*eff.text_align, ctx.is_rtl) : std::string_view{};
  const ResolvedTextColor tc =
      resolve_text_color(eff.fg_system, eff.fg_tone, eff.has_dark_fg, eff.color, eff.accentable, eff.has_adaptive_fg);

  writer.begin_object();
  writer.key("type");
  writer.str("TextBlock");
  writer.key("text");
  writer.str(content);
  writer.key("wrap");
  writer.boolean(wrap);
  if (!spacing.empty()) {
    writer.key("spacing");
    writer.str(spacing);
  }
  if (eff.font_size.has_value()) {
    writer.key("size");
    writer.str(map_font_size(*eff.font_size));
  }
  if (eff.font_weight.has_value()) {
    writer.key("weight");
    writer.str(map_font_weight(*eff.font_weight));
  }
  if (eff.max_lines.has_value() && *eff.max_lines > 0u) {
    writer.key("maxLines");
    writer.integer(static_cast<int64_t>(*eff.max_lines));
  }
  if (!align.empty()) {
    writer.key("horizontalAlignment");
    writer.str(align);
  }
  if (!tc.color.empty()) {
    writer.key("color");
    writer.str(tc.color);
  }
  if (tc.is_subtle) {
    writer.key("isSubtle");
    writer.boolean(true);
  }
  writer.end_object();
  return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
}

/// Emits an AC 1.5 `TextBlock` for `idx` inheriting ancestor `InheritedTextStyle`.
[[nodiscard]] inline EmitError emit_text_leaf(JsonWriter& writer, const TableEmitContext& ctx,
                                              const host::BoundTable& text_tbl, uint32_t idx,
                                              const InheritedTextStyle& inherited, std::string_view spacing) {
  const std::string_view content = text_tbl.at(idx).str(NV_TABLE_TEXT_TEXT, ctx.scene);
  const InheritedTextStyle eff = merge_text_style(ctx, idx, inherited);
  return emit_text_block(writer, ctx, content, eff, spacing);
}

/// Emits a validated AC 1.5 `Image` element for `idx`.
[[nodiscard]] inline EmitError emit_image_leaf(JsonWriter& writer, const TableEmitContext& ctx,
                                               const host::BoundTable& image_tbl, uint32_t idx,
                                               std::string_view spacing) {
  std::string_view url;
  const EmitError err = resolve_image_url(ctx, image_tbl, idx, url);
  if (err != EmitError::None) return err;

  const host::RowRef ir = image_tbl.at(idx);
  const std::string_view alt = ir.str(NV_TABLE_IMAGE_ALT, ctx.scene);
  std::string w_str;
  std::string h_str;
  if (ctx.layout.has(idx)) {
    const host::RowRef lr = ctx.layout.at(idx);
    const host::LengthValue lw = lr.length(NV_TABLE_LAYOUT_WIDTH);
    const host::LengthValue lh = lr.length(NV_TABLE_LAYOUT_HEIGHT);
    if (lw.unit == NV_LENGTH_POINTS && lw.value > 0.0f) w_str = format_px_token(lw.value);
    if (lh.unit == NV_LENGTH_POINTS && lh.value > 0.0f) h_str = format_px_token(lh.value);
  }
  if (w_str.empty()) {
    if (const auto iw = ir.opt_u32(NV_TABLE_IMAGE_INTRINSIC_WIDTH); iw.has_value() && *iw > 0u) {
      w_str = format_px_token(static_cast<float>(*iw));
    }
  }
  if (h_str.empty()) {
    if (const auto ih = ir.opt_u32(NV_TABLE_IMAGE_INTRINSIC_HEIGHT); ih.has_value() && *ih > 0u) {
      h_str = format_px_token(static_cast<float>(*ih));
    }
  }

  writer.begin_object();
  writer.key("type");
  writer.str("Image");
  writer.key("url");
  writer.str(url);
  if (!spacing.empty()) {
    writer.key("spacing");
    writer.str(spacing);
  }
  if (!w_str.empty()) {
    writer.key("width");
    writer.str(w_str);
  }
  if (!h_str.empty()) {
    writer.key("height");
    writer.str(h_str);
  }
  if (!alt.empty()) {
    writer.key("altText");
    writer.str(alt);
  }
  writer.end_object();
  return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
}

/// Emits an AC 1.5 `Action.OpenUrl` object.
inline void write_open_url_action(JsonWriter& writer, std::string_view title, std::string_view url) {
  writer.begin_object();
  writer.key("type");
  writer.str("Action.OpenUrl");
  if (!title.empty()) {
    writer.key("title");
    writer.str(title);
  }
  writer.key("url");
  writer.str(url);
  writer.end_object();
}

/// Emits a single-action AC 1.5 `ActionSet` wrapping `write_action(writer)`.
template <class WriteActionFn>
[[nodiscard]] inline EmitError emit_single_action_set(JsonWriter& writer, std::string_view spacing,
                                                      WriteActionFn&& write_action) {
  writer.begin_object();
  writer.key("type");
  writer.str("ActionSet");
  if (!spacing.empty()) {
    writer.key("spacing");
    writer.str(spacing);
  }
  writer.key("actions");
  writer.begin_array();
  const EmitError err = write_action(writer);
  if (err != EmitError::None) return err;
  writer.end_array();
  writer.end_object();
  return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
}

/// Emits a zero-item AC 1.5 `Column` with `"width": "stretch"` (Row spacer / SpaceBetween filler).
inline void write_stretch_spacer_column(JsonWriter& writer, std::string_view col_spacing) {
  writer.begin_object();
  writer.key("type");
  writer.str("Column");
  if (!col_spacing.empty()) {
    writer.key("spacing");
    writer.str(col_spacing);
  }
  writer.key("width");
  writer.str("stretch");
  writer.key("items");
  writer.begin_array();
  writer.end_array();
  writer.end_object();
}

[[nodiscard]] inline bool node_is_visible(const host::SceneReader& scene, const host::BoundTable& visual,
                                          uint32_t idx) noexcept {
  if (!scene.is_live(idx) || scene.box_kind(idx) == NV_BOX_KIND_NONE) return false;
  if (visual.has(idx) && visual.at(idx).bits(NV_TABLE_VISUAL_VISIBILITY) == NV_VISIBILITY_HIDDEN) {
    return false;
  }
  return true;
}

inline void collect_visible_children_in_scene(const host::SceneReader& scene, const host::BoundTable& visual,
                                              uint32_t idx, std::vector<uint32_t>& out) {
  const auto kids = scene.node_children(idx);
  if (!kids) return;
  for (const uint32_t raw_id : *kids) {
    const uint32_t child = host::node_index(raw_id);
    if (!node_is_visible(scene, visual, child)) continue;
    if (scene.box_kind(child) == NV_BOX_KIND_CONTENTS) {
      collect_visible_children_in_scene(scene, visual, child, out);
    } else {
      out.push_back(child);
    }
  }
}

/// Zero-allocation visible child probe returning `0`, `1`, or `2` (clamped at 2) and writing
/// the first visible child into `first_out` when found.
[[nodiscard]] inline uint32_t probe_visible_children_in_scene(const host::SceneReader& scene,
                                                              const host::BoundTable& visual, uint32_t idx,
                                                              uint32_t& first_out, uint32_t count = 0u,
                                                              uint32_t guard = 0u) noexcept {
  if (guard >= 16u || count >= 2u) return count;
  const auto kids = scene.node_children(idx);
  if (!kids) return count;
  for (const uint32_t raw_id : *kids) {
    const uint32_t child = host::node_index(raw_id);
    if (!node_is_visible(scene, visual, child)) continue;
    if (scene.box_kind(child) == NV_BOX_KIND_CONTENTS) {
      count = probe_visible_children_in_scene(scene, visual, child, first_out, count, guard + 1u);
      if (count >= 2u) return 2u;
    } else {
      if (count == 0u) first_out = child;
      ++count;
      if (count >= 2u) return 2u;
    }
  }
  return count;
}

[[nodiscard]] inline bool node_has_border(const host::BoundTable& visual, const host::BoundTable& adaptive_paint,
                                          uint32_t idx) noexcept {
  if (!visual.has(idx) || visual.at(idx).f32(NV_TABLE_VISUAL_BORDER_WIDTH) <= 0.0f) return false;
  if (visual.at(idx).opt_color(NV_TABLE_VISUAL_BORDER_COLOR).value_or(host::Rgba{}).a() > 0u) return true;
  if (adaptive_paint.has(idx)) {
    const host::RowRef ap = adaptive_paint.at(idx);
    return ap.bits(NV_TABLE_ADAPTIVE_PAINT_BORDER_SYSTEM) != NV_SYSTEM_COLOR_NONE ||
           ap.opt_color(NV_TABLE_ADAPTIVE_PAINT_DARK_BORDER).has_value();
  }
  return false;
}

[[nodiscard]] inline std::string_view node_container_style(const TableEmitContext& ctx, uint32_t idx) noexcept {
  uint32_t bg_sys = NV_SYSTEM_COLOR_NONE;
  uint32_t bg_tone = NV_SEMANTIC_TONE_DEFAULT;
  bool has_dark_bg = false;
  const bool has_adaptive_row = ctx.adaptive_paint.has(idx);
  if (has_adaptive_row) {
    const host::RowRef ap = ctx.adaptive_paint.at(idx);
    bg_sys = ap.bits(NV_TABLE_ADAPTIVE_PAINT_BG_SYSTEM);
    bg_tone = ap.bits(NV_TABLE_ADAPTIVE_PAINT_BG_TONE);
    has_dark_bg = ap.opt_color(NV_TABLE_ADAPTIVE_PAINT_DARK_BG).has_value();
  }
  const host::Rgba bg =
      ctx.visual.has(idx) ? ctx.visual.at(idx).opt_color(NV_TABLE_VISUAL_BACKGROUND).value_or(host::Rgba{})
                          : host::Rgba{};
  return resolve_container_style(bg_sys, bg_tone, has_dark_bg, bg, node_is_accentable(ctx, idx), has_adaptive_row);
}

[[nodiscard]] inline bool node_has_visual_card_box(const TableEmitContext& ctx, uint32_t idx) noexcept {
  if (node_has_border(ctx.visual, ctx.adaptive_paint, idx) || node_is_accentable(ctx, idx)) return true;
  if (ctx.visual.has(idx) && ctx.visual.at(idx).f32(NV_TABLE_VISUAL_BORDER_RADIUS) > 0.0f) return true;
  return !node_container_style(ctx, idx).empty();
}

[[nodiscard]] inline bool node_is_separator(const host::BoundTable& accessibility, uint32_t idx) noexcept {
  return accessibility.has(idx) &&
         accessibility.at(idx).opt_u32(NV_TABLE_ACCESSIBILITY_ROLE).value_or(UINT32_MAX) == NV_ARIA_ROLE_SEPARATOR;
}

[[nodiscard]] inline std::string_view column_row_spacing_for(const host::BoundTable& layout, uint32_t idx) noexcept {
  return (layout.has(idx) && layout.at(idx).length(NV_TABLE_LAYOUT_ROW_GAP).unit == NV_LENGTH_POINTS)
             ? map_gap_to_spacing(layout.at(idx).length(NV_TABLE_LAYOUT_ROW_GAP).value)
             : std::string_view{};
}

inline void append_descendant_text_in_scene(const host::SceneReader& scene, const host::BoundTable& visual,
                                            const host::BoundTable& text, uint32_t idx, std::string& out,
                                            uint32_t guard = 0u) {
  if (guard >= 12u || !node_is_visible(scene, visual, idx)) return;
  if (text.has(idx)) {
    out.append(text.at(idx).str(NV_TABLE_TEXT_TEXT, scene));
  }
  const auto kids = scene.node_children(idx);
  if (!kids) return;
  for (const uint32_t raw_id : *kids) {
    append_descendant_text_in_scene(scene, visual, text, host::node_index(raw_id), out, guard + 1u);
  }
}

inline void write_container_chrome_fields(JsonWriter& writer, const TableEmitContext& ctx, uint32_t idx,
                                          std::string_view spacing, std::string_view v_align) {
  const bool inherits_os_card_chrome =
      ctx.widget_style.has(idx) &&
      (ctx.widget_style.at(idx).bits(NV_TABLE_WIDGET_STYLE_STYLE_FLAGS) & WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE) != 0u;
  const bool bordered = !inherits_os_card_chrome && node_has_border(ctx.visual, ctx.adaptive_paint, idx);
  std::string_view style = node_container_style(ctx, idx);
  if (bordered && style.empty()) style = "default";
  if (!style.empty() && !(inherits_os_card_chrome && style == "default")) {
    writer.key("style");
    writer.str(style);
  }
  if (bordered) {
    // Invariant: `showBorder: true` is ALWAYS paired with an explicit `style` above.
    writer.key("showBorder");
    writer.boolean(true);
  }
  if (!inherits_os_card_chrome && ctx.visual.has(idx) &&
      ctx.visual.at(idx).f32(NV_TABLE_VISUAL_BORDER_RADIUS) > 0.0f) {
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

[[nodiscard]] inline EmitError emit_separator_leaf(JsonWriter& writer, std::string_view spacing) {
  writer.begin_object();
  writer.key("type");
  writer.str("Container");
  if (!spacing.empty()) {
    writer.key("spacing");
    writer.str(spacing);
  }
  writer.key("separator");
  writer.boolean(true);
  writer.key("items");
  writer.begin_array();
  writer.end_array();
  writer.end_object();
  return writer.ok() ? EmitError::None : EmitError::PayloadTooLarge;
}

[[nodiscard]] inline std::string resolve_column_width_token(const host::BoundTable& layout, uint32_t child,
                                                            bool distribute_evenly) {
  if (layout.has(child)) {
    const host::RowRef clr = layout.at(child);
    if (clr.f32(NV_TABLE_LAYOUT_FLEX_GROW) > 0.0f) return "stretch";
    const host::LengthValue cw = clr.length(NV_TABLE_LAYOUT_WIDTH);
    if (cw.unit == NV_LENGTH_POINTS && cw.value > 0.0f) return format_px_token(cw.value);
  }
  return distribute_evenly ? "stretch" : "auto";
}

[[nodiscard]] inline bool is_zstack_children(const host::BoundTable& layout,
                                             const std::vector<uint32_t>& kids) noexcept {
  if (kids.size() < 2u) return false;
  for (size_t i = 1u; i < kids.size(); ++i) {
    if (!layout.has(kids[i]) || layout.at(kids[i]).bits(NV_TABLE_LAYOUT_POSITION) != NV_POSITION_ABSOLUTE) {
      return false;
    }
  }
  return true;
}

[[nodiscard]] inline std::string_view action_style_for_container_bg(std::string_view bg_style) noexcept {
  if (bg_style == "accent") return "positive";
  if (bg_style == "attention") return "destructive";
  return {};
}

}  // namespace detail

}  // namespace nv::widgets_windows
