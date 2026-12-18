// Shared C++20 `nv.button` + `nv.pressable` state decoder and style projection for desktop
// native leaves (GTK4, Qt Widgets/Quick, Windows Win32/D2D).
//
// Zero hand-copied constants: every default color, padding, height, radius, border width, and
// font size comes directly from generated `nv_button_policy.generated.h` (`BUTTON_POLICY`).
#pragma once

#include <nv/button/nv_button_policy.generated.h>
#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/nv_button_values.generated.h>
#include <nv/button/policy.hpp>

#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <limits>
#include <optional>
#include <string>
#include <string_view>

namespace nv::button {

[[nodiscard]] constexpr uint8_t clamp_variant(uint8_t variant) noexcept {
  return variant < NV_BUTTON_VARIANT_FILL_RGBA_COUNT ? variant : static_cast<uint8_t>(NV_BUTTON_VARIANT_PRIMARY);
}

[[nodiscard]] constexpr uint8_t clamp_size(uint8_t size) noexcept {
  return size < NV_BUTTON_HEIGHT_PX_COUNT ? size : static_cast<uint8_t>(NV_BUTTON_SIZE_MD);
}

[[nodiscard]] constexpr uint8_t clamp_role(uint8_t role) noexcept {
  return role <= NV_BUTTON_ROLE_RESET ? role : static_cast<uint8_t>(NV_BUTTON_ROLE_BUTTON);
}

[[nodiscard]] inline float policy_height_px(uint8_t size) noexcept {
  return static_cast<float>(NV_BUTTON_HEIGHT_PX[clamp_size(size)]);
}

[[nodiscard]] inline float policy_hpad_px(uint8_t size) noexcept {
  return static_cast<float>(NV_BUTTON_HPAD_PX[clamp_size(size)]);
}

[[nodiscard]] inline float policy_vpad_px(uint8_t size) noexcept {
  return static_cast<float>(NV_BUTTON_VPAD_PX[clamp_size(size)]);
}

[[nodiscard]] inline float policy_font_size_px(uint8_t size) noexcept {
  return static_cast<float>(NV_BUTTON_FONT_SIZE_PX[clamp_size(size)]);
}

[[nodiscard]] constexpr float policy_radius_px() noexcept { return static_cast<float>(NV_BUTTON_RADIUS_PX); }

[[nodiscard]] constexpr float policy_border_px() noexcept { return static_cast<float>(NV_BUTTON_BORDER_PX); }

[[nodiscard]] inline host::Rgba policy_variant_fill(uint8_t variant, bool dark = false) noexcept {
  return host::Rgba{palette_for_variant(variant, dark).fill_rgba};
}

[[nodiscard]] inline host::Rgba policy_variant_fg(uint8_t variant, bool dark = false) noexcept {
  return host::Rgba{palette_for_variant(variant, dark).fg_rgba};
}

[[nodiscard]] inline host::Rgba policy_variant_border(uint8_t variant, bool dark = false) noexcept {
  return host::Rgba{palette_for_variant(variant, dark).border_rgba};
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `ButtonMeasureHook` and Apple `ButtonViewComponent`.
[[nodiscard]] inline bool measure_button_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  const uint8_t sz = clamp_size(static_cast<uint8_t>(host::leaf_row_bits(input, NV_TABLE_BUTTON_SIZE, 1u)));
  const float min_h = policy_height_px(sz);
  const float pad_x = policy_hpad_px(sz);
  const float pad_y = policy_vpad_px(sz);
  const float font_size =
      (input.flags & NV_LEAF_MEASURE_FONT_SIZE_EXPLICIT) != 0u && std::isfinite(input.font_size) && input.font_size > 0.0f
          ? input.font_size
          : policy_font_size_px(sz);
  const uint16_t font_weight =
      (input.flags & NV_LEAF_MEASURE_FONT_WEIGHT_EXPLICIT) != 0u && input.font_weight > 0u ? input.font_weight : 600u;
  const float exp_px = host::leaf_clamp_non_neg(input.padding_x);
  const float exp_py = host::leaf_clamp_non_neg(input.padding_y);
  const float exp_bw = host::leaf_clamp_non_neg(input.border_width);
  const float extra_px = std::max(0.0f, pad_x * 2.0f - exp_px);
  const float extra_py = std::max(0.0f, pad_y * 2.0f - exp_py);
  const float min_cw = std::max(0.0f, min_h - exp_px - exp_bw * 2.0f);
  const float min_ch = std::max(0.0f, min_h - exp_py - exp_bw * 2.0f);
  float max_text_w = std::numeric_limits<float>::infinity();
  if (host::leaf_has_known(input.known_width)) {
    max_text_w = std::max(0.0f, host::leaf_clamp_non_neg(input.known_width) - extra_px);
  } else if (input.avail_width_kind == NV_AVAIL_SPACE_DEFINITE) {
    max_text_w = std::max(0.0f, host::leaf_clamp_non_neg(input.avail_width) - extra_px);
  } else if (input.avail_width_kind == NV_AVAIL_SPACE_MIN_CONTENT) {
    max_text_w = 0.0f;
  }
  const std::string_view label = host::leaf_row_str(input, NV_TABLE_BUTTON_LABEL);
  float text_w = 0.0f;
  float text_h = font_size * 1.2f;
  if (!label.empty()) host::leaf_measure_text(input, label, font_size, font_weight, max_text_w, text_w, text_h);
  if (host::leaf_row_bits(input, NV_TABLE_BUTTON_LOADING) != 0u) {
    float lw = 0.0f;
    float lh = 0.0f;
    host::leaf_measure_text(input, "...", font_size, font_weight, max_text_w, lw, lh);
    text_w = std::max(text_w, lw);
    text_h = std::max(text_h, lh);
  }
  out_w = host::leaf_has_known(input.known_width) ? host::leaf_clamp_non_neg(input.known_width)
                                                  : std::max(text_w + extra_px, min_cw);
  out_h = host::leaf_has_known(input.known_height) ? host::leaf_clamp_non_neg(input.known_height)
                                                   : std::max(text_h + extra_py, min_ch);
  return true;
}

/// Multiplies `c`'s alpha channel by `factor` clamped to `[0, 1]`.
[[nodiscard]] inline host::Rgba scale_alpha(host::Rgba c, float factor) noexcept {
  const float clamped = std::isfinite(factor) ? std::clamp(factor, 0.0f, 1.0f) : 1.0f;
  const auto a = static_cast<uint8_t>(std::lround(static_cast<float>(c.a()) * clamped));
  return host::rgba_color(c.r(), c.g(), c.b(), a);
}

/// Re-exported shared visual-child predicate (`nv/paint_helpers.hpp`).
using host::has_visual_children;

/// Three-dot centered loading indicator geometry shared by Qt Quick and Windows D2D painters.
struct LoadingDotsGeometry {
  float radius = 0.0f;
  float cx = 0.0f;
  float cy = 0.0f;
  float spacing = 0.0f;
};

[[nodiscard]] inline LoadingDotsGeometry compute_loading_dots(float x, float y, float w, float h) noexcept {
  const float r = std::clamp(h * 0.08f, 2.0f, 4.0f);
  return LoadingDotsGeometry{r, x + w * 0.5f, y + h * 0.5f, r * 3.2f};
}

/// Explicit `nv.visual` and `nv.typography` overrides present on a `nv.button` node.
struct ButtonStyleOverrides {
  std::optional<host::Rgba> background_color;
  std::optional<host::Rgba> border_color;
  std::optional<float> border_width;
  std::optional<float> border_radius;
  std::optional<float> opacity;
  std::optional<host::Rgba> text_color;
  std::optional<float> font_size;
  std::optional<uint16_t> font_weight;

  [[nodiscard]] constexpr bool any() const noexcept {
    return background_color.has_value() || border_color.has_value() || border_width.has_value() ||
           border_radius.has_value() || opacity.has_value() || text_color.has_value() || font_size.has_value() ||
           font_weight.has_value();
  }

  friend bool operator==(const ButtonStyleOverrides&, const ButtonStyleOverrides&) = default;
};

/// Fully resolved state and style projection for one `nv.button` node.
struct ButtonResolvedState {
  std::string label;
  uint8_t variant = static_cast<uint8_t>(NV_BUTTON_VARIANT_PRIMARY);
  uint8_t size = static_cast<uint8_t>(NV_BUTTON_SIZE_MD);
  uint8_t role = static_cast<uint8_t>(NV_BUTTON_ROLE_BUTTON);
  bool disabled = false;
  bool loading = false;
  bool core_disabled = false;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;
  /// Effective color scheme: the nearest explicit `Visual.color_scheme`, else the host default.
  bool is_dark = false;

  ButtonStyleOverrides overrides;

  host::Rgba background_color{};
  host::Rgba foreground_color{};
  host::Rgba border_color{};
  float border_width = 0.0f;
  float border_radius = 0.0f;
  float opacity = 1.0f;
  float font_size = 0.0f;
  uint16_t font_weight = 600u;
  std::string font_family;
  float min_height = 0.0f;
  float padding_x = 0.0f;
  float padding_y = 0.0f;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || loading || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }
  [[nodiscard]] constexpr bool is_submit() const noexcept { return role == NV_BUTTON_ROLE_SUBMIT; }
  [[nodiscard]] constexpr bool has_border() const noexcept { return border_width > 0.0f && border_color.a() > 0u; }
  [[nodiscard]] constexpr bool has_custom_style() const noexcept { return tint.has_value() || overrides.any(); }
  /// Alpha dim factor for layered hosts (GTK/Qt/Win D2D) that already apply `Visual.opacity` at
  /// the widget/layer level: applies `0.5f` only when disabled without an explicit `Visual.opacity`.
  [[nodiscard]] constexpr float disabled_alpha_scale() const noexcept {
    return (!overrides.opacity.has_value() && effective_disabled()) ? 0.5f : 1.0f;
  }

  /// Label text displayed by native OS push buttons (`GtkButton`, `QPushButton`, Win32 `BUTTON`).
  /// Returns empty when visual children exist (native button defers to children).
  [[nodiscard]] std::string display_label() const {
    if (has_visual_children) return {};
    if (loading) return label.empty() ? std::string("...") : (label + "...");
    return label;
  }

  friend bool operator==(const ButtonResolvedState&, const ButtonResolvedState&) = default;
};

/// Owned snapshot of one node's `nv.pressable` row.
struct PressableState {
  uint8_t role = static_cast<uint8_t>(NV_BUTTON_ROLE_BUTTON);
  bool disabled = false;
  bool loading = false;
  bool core_disabled = false;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || loading || core_disabled; }

  friend bool operator==(const PressableState&, const PressableState&) = default;
};

/// Resolves one `nv.button` node's fields, `Visual`/`Typography` overrides, `BUTTON_POLICY`
/// defaults, and `has_visual_children` deferral flag into `out`.
/// Returns `false` when `node_index` has no row in `button_table`.
[[nodiscard]] inline bool resolve_button_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                               const host::TableReader& button_table, uint32_t node_index,
                                               ButtonResolvedState& out, bool default_dark = false) {
  const std::optional<uint32_t> row_idx = button_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&button_table, *row_idx, &NV_TABLE_BUTTON_DESC);
  out = ButtonResolvedState{};
  out.label.assign(r.str(NV_TABLE_BUTTON_LABEL, scene));
  out.variant = clamp_variant(static_cast<uint8_t>(r.bits(NV_TABLE_BUTTON_VARIANT)));
  out.size = clamp_size(static_cast<uint8_t>(r.bits(NV_TABLE_BUTTON_SIZE)));
  out.role = clamp_role(static_cast<uint8_t>(r.bits(NV_TABLE_BUTTON_ROLE)));
  out.disabled = r.boolean(NV_TABLE_BUTTON_DISABLED);
  out.loading = r.boolean(NV_TABLE_BUTTON_LOADING);
  out.tint = r.opt_color(NV_TABLE_BUTTON_TINT);
  out.has_visual_children = has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  out.is_dark = host::resolve_effective_is_dark(scene, tables.visual, node_index, default_dark);

  if (const NvNodeRow* node_row = scene.row(node_index)) {
    if (const host::RowRef vr = tables.visual.at(node_index, *node_row); vr.present()) {
      const host::Rgba bg{vr.bits(NV_TABLE_VISUAL_BACKGROUND)};
      if (bg.a() > 0u) out.overrides.background_color = bg;

      const host::Rgba bc{vr.bits(NV_TABLE_VISUAL_BORDER_COLOR)};
      if (bc.a() > 0u) out.overrides.border_color = bc;

      const float bw = vr.f32(NV_TABLE_VISUAL_BORDER_WIDTH);
      if (std::isfinite(bw) && bw > 0.0f) out.overrides.border_width = bw;

      const float br = vr.f32(NV_TABLE_VISUAL_BORDER_RADIUS);
      if (std::isfinite(br) && br > 0.0f) out.overrides.border_radius = br;

      const float op = vr.f32(NV_TABLE_VISUAL_OPACITY);
      if (std::isfinite(op) && op >= 0.0f && op < 1.0f) out.overrides.opacity = op;
    }

    if (const host::RowRef tr = tables.typography.at(node_index, *node_row); tr.present()) {
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_COLOR)) {
        out.overrides.text_color = host::Rgba{tr.bits(NV_TABLE_TYPOGRAPHY_COLOR)};
      }
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_SIZE)) {
        const float sz = tr.f32(NV_TABLE_TYPOGRAPHY_FONT_SIZE);
        if (std::isfinite(sz) && sz > 0.0f) out.overrides.font_size = sz;
      }
      if (tr.is_explicit(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
        const uint32_t fw = tr.bits(NV_TABLE_TYPOGRAPHY_FONT_WEIGHT);
        if (fw > 0u) out.overrides.font_weight = static_cast<uint16_t>(fw);
      }
    }
  }

  // Project policy defaults + tint + explicit overrides (matching Skia and Web leaves).
  out.min_height = policy_height_px(out.size);
  out.padding_x = policy_hpad_px(out.size);
  out.padding_y = policy_vpad_px(out.size);

  const host::Rgba default_fill =
      (out.variant == NV_BUTTON_VARIANT_PRIMARY && out.tint.has_value()) ? *out.tint : policy_variant_fill(out.variant, out.is_dark);
  out.background_color = out.overrides.background_color.value_or(default_fill);

  const host::Rgba default_border =
      ((out.variant == NV_BUTTON_VARIANT_OUTLINE || out.variant == NV_BUTTON_VARIANT_SECONDARY) && out.tint.has_value())
          ? *out.tint
          : policy_variant_border(out.variant, out.is_dark);
  out.border_color = out.overrides.border_color.value_or(default_border);
  out.border_width = out.overrides.border_width.value_or(default_border.a() > 0u ? policy_border_px() : 0.0f);
  out.border_radius = out.overrides.border_radius.value_or(policy_radius_px());

  const host::Rgba default_fg =
      ((out.variant == NV_BUTTON_VARIANT_GHOST || out.variant == NV_BUTTON_VARIANT_OUTLINE) && out.tint.has_value())
          ? *out.tint
          : policy_variant_fg(out.variant, out.is_dark);
  out.foreground_color = out.overrides.text_color.value_or(default_fg);

  out.font_size = out.overrides.font_size.value_or(policy_font_size_px(out.size));
  out.font_weight = out.overrides.font_weight.value_or(600u);
  out.font_family.assign(host::resolve_inherited_text_style(scene, tables.typography, node_index).font_family);
  out.opacity = out.overrides.opacity.value_or(out.effective_disabled() ? 0.5f : 1.0f);
  return true;
}

/// Decodes one `nv.pressable` row at `node_index` into `out`.
[[nodiscard]] inline bool resolve_pressable_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                                  const host::TableReader& pressable_table, uint32_t node_index,
                                                  PressableState& out) noexcept {
  const std::optional<uint32_t> row_idx = pressable_table.row_of_node(node_index);
  if (!row_idx) return false;
  const host::RowRef r(&pressable_table, *row_idx, &NV_TABLE_PRESSABLE_DESC);
  out.role = clamp_role(static_cast<uint8_t>(r.bits(NV_TABLE_PRESSABLE_ROLE)));
  out.disabled = r.boolean(NV_TABLE_PRESSABLE_DISABLED);
  out.loading = r.boolean(NV_TABLE_PRESSABLE_LOADING);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.button`:
///   bit 0 = `has_visual_children` (standalone native label button vs child container),
///   bit 1 = `role == NV_BUTTON_ROLE_SUBMIT` (when `include_submit_role` is true, e.g. Win32 `BS_DEFPUSHBUTTON`).
[[nodiscard]] inline uint16_t button_subtag(const host::SceneReader& scene, uint32_t node_index,
                                            bool include_submit_role = false) noexcept {
  uint16_t tag = has_visual_children(scene, node_index) ? 1u : 0u;
  if (include_submit_role) {
    if (const auto tbl = scene.find_table(host::Key64{NV_TABLE_BUTTON_KEY})) {
      if (const auto row = tbl->row_of_node(node_index)) {
        const host::RowRef r(&*tbl, *row, &NV_TABLE_BUTTON_DESC);
        if (r.bits(NV_TABLE_BUTTON_ROLE) == NV_BUTTON_ROLE_SUBMIT) tag |= 2u;
      }
    }
  }
  return tag;
}

}  // namespace nv::button
