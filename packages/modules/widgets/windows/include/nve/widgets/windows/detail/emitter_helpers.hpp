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

#include <nve/generated/nve_tables.generated.h>
#include <nve/host/bound_table.hpp>
#include <nve/host/core_resources.hpp>
#include <nve/host/scene_reader.hpp>
#include <nve/widgets/windows/color_map.hpp>
#include <nve/widgets/windows/detail/table_adapters.hpp>
#include <nve/widgets/windows/json_writer.hpp>
#include <nve/widgets/windows/widget_codec.hpp>

namespace nve::widgets_windows {

/// Cross-platform hard widget tree depth cap (`0` = root, `8` = deepest allowed descendant).
inline constexpr uint32_t MAX_WIDGET_TREE_DEPTH = 8u;
/// Maximum allowed byte length of an inline SVG data-URI on `nve.image` (`8 KiB`).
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

/// Validates an `nve.image` `ImageSource` against Windows Widgets Board rules:
/// - Rejects `EncodedBytes` and raster `data:image/*` (`InlineRasterForbidden`)
/// - Rejects `ms-appx:///` and non-https schemes (`ForbiddenImageUri`)
/// - Permits `https://...` or `data:image/svg+xml...` strictly `< 8 KiB`
[[nodiscard]] inline EmitError validate_image_source(const host::ImageSource& src, std::string_view& out_url) noexcept {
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

/// Resolves and validates an `nve.image` node's URL from `ctx`.
[[nodiscard]] inline EmitError resolve_image_url(const TableEmitContext& ctx, const host::BoundTable& image_tbl,
                                                 uint32_t idx, std::string_view& out_url) {
  const uint32_t res_id = image_tbl.at(idx).bits(NVE_TABLE_IMAGE_SRC);
  const auto res = ctx.find_resource(res_id);
  if (!res || res->kind != host::kImageSrcKind.value) return EmitError::ForbiddenImageUri;
  const auto decoded = host::decode_image_src(res->bytes);
  if (!decoded) return EmitError::ForbiddenImageUri;
  return validate_image_source(*decoded, out_url);
}

/// Emits an AC 1.5 `TextBlock` for `idx` with `wrap: true` (unless `WhiteSpace::NoWrap`),
/// deterministic px/weight buckets, and `SystemColor` -> `SemanticTone` -> fixed RGBA precedence.
[[nodiscard]] inline EmitError emit_text_leaf(JsonWriter& writer, const TableEmitContext& ctx,
                                              const host::BoundTable& text_tbl, uint32_t idx,
                                              std::string_view spacing) {
  const std::string_view content = text_tbl.at(idx).str(NVE_TABLE_TEXT_TEXT, ctx.scene);
  bool wrap = true;
  std::optional<float> font_size;
  std::optional<uint16_t> font_weight;
  std::optional<uint32_t> max_lines;
  std::string_view align{};
  std::optional<host::Rgba> explicit_rgba;

  if (ctx.typography.has(idx)) {
    const host::RowRef tr = ctx.typography.at(idx);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE)) {
      wrap = tr.bits(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE) != NVE_WHITE_SPACE_NO_WRAP;
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_SIZE)) font_size = tr.f32(NVE_TABLE_TYPOGRAPHY_FONT_SIZE);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
      font_weight = static_cast<uint16_t>(tr.bits(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT));
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_MAX_LINES)) max_lines = tr.opt_u32(NVE_TABLE_TYPOGRAPHY_MAX_LINES);
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN)) {
      align = map_text_align(tr.bits(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN), ctx.is_rtl);
    }
    if (tr.is_explicit(NVE_TABLE_TYPOGRAPHY_COLOR)) explicit_rgba = tr.opt_color(NVE_TABLE_TYPOGRAPHY_COLOR);
  }

  uint32_t fg_sys = NVE_SYSTEM_COLOR_NONE;
  uint32_t fg_tone = NVE_SEMANTIC_TONE_DEFAULT;
  bool has_dark_fg = false;
  if (ctx.adaptive_paint.has(idx)) {
    const host::RowRef ap = ctx.adaptive_paint.at(idx);
    fg_sys = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_FG_SYSTEM);
    fg_tone = ap.bits(NVE_TABLE_ADAPTIVE_PAINT_FG_TONE);
    has_dark_fg = ap.opt_color(NVE_TABLE_ADAPTIVE_PAINT_DARK_FG).has_value();
  }
  const ResolvedTextColor tc =
      resolve_text_color(fg_sys, fg_tone, has_dark_fg, explicit_rgba, node_is_accentable(ctx, idx));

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
  if (font_size.has_value()) {
    writer.key("size");
    writer.str(map_font_size(*font_size));
  }
  if (font_weight.has_value()) {
    writer.key("weight");
    writer.str(map_font_weight(*font_weight));
  }
  if (max_lines.has_value() && *max_lines > 0u) {
    writer.key("maxLines");
    writer.integer(static_cast<int64_t>(*max_lines));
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

/// Emits a validated AC 1.5 `Image` element for `idx`.
[[nodiscard]] inline EmitError emit_image_leaf(JsonWriter& writer, const TableEmitContext& ctx,
                                               const host::BoundTable& image_tbl, uint32_t idx,
                                               std::string_view spacing) {
  std::string_view url;
  const EmitError err = resolve_image_url(ctx, image_tbl, idx, url);
  if (err != EmitError::None) return err;

  const host::RowRef ir = image_tbl.at(idx);
  const std::string_view alt = ir.str(NVE_TABLE_IMAGE_ALT, ctx.scene);
  std::string w_str;
  std::string h_str;
  if (ctx.layout.has(idx)) {
    const host::RowRef lr = ctx.layout.at(idx);
    const host::LengthValue lw = lr.length(NVE_TABLE_LAYOUT_WIDTH);
    const host::LengthValue lh = lr.length(NVE_TABLE_LAYOUT_HEIGHT);
    if (lw.unit == NVE_LENGTH_POINTS && lw.value > 0.0f) w_str = format_px_token(lw.value);
    if (lh.unit == NVE_LENGTH_POINTS && lh.value > 0.0f) h_str = format_px_token(lh.value);
  }
  if (w_str.empty()) {
    if (const auto iw = ir.opt_u32(NVE_TABLE_IMAGE_INTRINSIC_WIDTH); iw.has_value() && *iw > 0u) {
      w_str = format_px_token(static_cast<float>(*iw));
    }
  }
  if (h_str.empty()) {
    if (const auto ih = ir.opt_u32(NVE_TABLE_IMAGE_INTRINSIC_HEIGHT); ih.has_value() && *ih > 0u) {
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

}  // namespace detail

}  // namespace nve::widgets_windows
