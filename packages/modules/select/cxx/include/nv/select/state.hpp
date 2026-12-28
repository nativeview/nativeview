// Shared C++20 `nv.select` state decoder, zero-copy `nv.res.select_options` flat-word validator,
// index payload codec, generated policy accessors, `SelectOptionsCache`, and fallback trigger
// geometry for desktop native leaves (GTK4 `GtkDropDown`, Qt Widgets `QComboBox` / Quick
// `QQuickPaintedItem`, Windows Win32 `WC_COMBOBOXW` / Direct2D fallback).
//
// Zero hand-copied constants: every default dimension, color, and resource kind comes directly
// from generated `nv_select_policy.generated.h` and `nv_select_tables.generated.h`.
#pragma once

#include <nv/select/nv_select_policy.generated.h>
#include <nv/select/nv_select_tables.generated.h>

#include <nv/host/component_registry.hpp>
#include <nv/host/leaf_measure.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/utf8.h>
#include <nv/option_list.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::select {

/// Canonical `FlatResource::KIND` for `SelectOptions` (`nv.res.select_options`).
inline constexpr host::Key64 kSelectOptionsKind{NV_TABLE_SELECT_OPTIONS_RESOURCE_KIND};
static_assert(kSelectOptionsKind.value == host::Key64::of("nv.res.select_options").value);

/// Maximum number of options permitted in one `nv.res.select_options` resource.
inline constexpr size_t kMaxSelectOptions = 2048u;
/// Maximum UTF-8 byte length permitted for any option `value` or `label`.
inline constexpr size_t kMaxSelectStrBytes = 1024u;
/// Sentinel `u32` payload indicating no option is selected (`None`).
inline constexpr uint32_t kSelectNone = UINT32_MAX;

[[nodiscard]] constexpr float policy_default_height_px() noexcept {
  return static_cast<float>(NV_SELECT_DEFAULT_HEIGHT_PX);
}
[[nodiscard]] constexpr float policy_min_width_px() noexcept {
  return static_cast<float>(NV_SELECT_MIN_WIDTH_PX);
}
[[nodiscard]] constexpr float policy_corner_radius_px() noexcept {
  return static_cast<float>(NV_SELECT_CORNER_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_popup_max_radius_px() noexcept {
  return static_cast<float>(NV_SELECT_POPUP_MAX_RADIUS_PX);
}
[[nodiscard]] constexpr float policy_padding_x_px() noexcept {
  return static_cast<float>(NV_SELECT_PADDING_X_PX);
}
[[nodiscard]] constexpr float policy_chevron_size_px() noexcept {
  return static_cast<float>(NV_SELECT_CHEVRON_SIZE_PX);
}
[[nodiscard]] constexpr float policy_chevron_gap_px() noexcept {
  return static_cast<float>(NV_SELECT_CHEVRON_GAP_PX);
}
[[nodiscard]] constexpr float policy_font_size_px() noexcept {
  return static_cast<float>(NV_SELECT_FONT_SIZE_PX);
}
[[nodiscard]] constexpr host::Rgba policy_bg_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_BG_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_text_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_TEXT_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_placeholder_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_PLACEHOLDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_bg_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_DARK_BG_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_border_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_DARK_BORDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_text_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_DARK_TEXT_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_dark_placeholder_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_DARK_PLACEHOLDER_RGBA)};
}
[[nodiscard]] constexpr host::Rgba policy_tint_color() noexcept {
  return host::Rgba{static_cast<uint32_t>(NV_SELECT_TINT_RGBA)};
}
[[nodiscard]] constexpr float policy_disabled_alpha() noexcept {
  return static_cast<float>(NV_SELECT_DISABLED_ALPHA_PCT) / 100.0f;
}

/// Preferred border-box trigger width for a label `text_w` wide: the label, chevron, gap and
/// default padding (topped up past explicit padding), plus explicit padding and border, floored at
/// the minimum width. Mirrors Rust `nativeview_select::policy::select_preferred_width`.
[[nodiscard]] inline float preferred_trigger_width(const NvLeafMeasureInput& input, float text_w) noexcept {
  const float exp_px = host::leaf_clamp_non_neg(input.padding_x);
  const float inset_x = exp_px + host::leaf_clamp_non_neg(input.border_width) * 2.0f;
  const float topped_up_padding = std::max(0.0f, policy_padding_x_px() * 2.0f - exp_px);
  const float chrome = policy_chevron_size_px() + policy_chevron_gap_px() + topped_up_padding;
  return std::max(host::leaf_clamp_non_neg(text_w) + chrome + inset_x, policy_min_width_px());
}

/// Whether a trigger shows its placeholder: no option selected or the index out of the
/// `option_count` options. Mirrors Rust `nativeview_select::select_shows_placeholder`.
[[nodiscard]] constexpr bool select_shows_placeholder(int32_t selected_index, uint32_t option_count) noexcept {
  return selected_index < 0 || static_cast<uint32_t>(selected_index) >= option_count;
}

/// Calls `f(label)` for every non-empty label a trigger must fit: each `sizing_labels` line (every
/// option label; measurers cannot see the options resource), and `placeholder` while no option is
/// selected.
template <typename F>
inline void for_each_trigger_label(const NvLeafMeasureInput& input, F&& f) {
  uint32_t options = 0u;
  host::leaf_for_each_line(host::leaf_row_str(input, NV_TABLE_SELECT_SIZING_LABELS), [&](std::string_view label) {
    ++options;
    if (!label.empty()) f(label);
  });
  const auto selected = static_cast<int32_t>(host::leaf_row_bits(input, NV_TABLE_SELECT_SELECTED_INDEX,
                                                                 static_cast<uint32_t>(-1)));
  if (select_shows_placeholder(selected, options)) {
    const std::string_view placeholder = host::leaf_row_str(input, NV_TABLE_SELECT_PLACEHOLDER);
    if (!placeholder.empty()) f(placeholder);
  }
}

/// Widest trigger label (`for_each_trigger_label`) at `font_size` / `font_weight`, measured with
/// `input.measure_text`.
[[nodiscard]] inline host::LeafLineWidths measure_trigger_labels(const NvLeafMeasureInput& input, float font_size,
                                                                 uint16_t font_weight) noexcept {
  host::LeafLineWidths out{};
  for_each_trigger_label(input, [&](std::string_view label) {
    const host::LeafLineWidths line = host::leaf_measure_lines(input, label, font_size, font_weight);
    out.max_width = std::max(out.max_width, line.max_width);
    out.max_height = std::max(out.max_height, line.max_height);
    ++out.count;
  });
  return out;
}

/// Intrinsic `nv/host/leaf_measure.hpp` helper matching Rust `SelectMeasureHook`: the trigger fits
/// the widest of its option labels (and placeholder while unselected) at the authored (else policy) font, at least
/// `min_height` tall (the toolkit's control height; the policy height by default).
[[nodiscard]] inline bool measure_select_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h,
                                              float min_height = policy_default_height_px()) noexcept {
  if (host::leaf_has_visual_children(input)) return false;
  float font_size = 0.0f;
  uint16_t font_weight = 0u;
  host::leaf_authored_font_or(input, policy_font_size_px(), 400u, font_size, font_weight);
  const host::LeafLineWidths text = measure_trigger_labels(input, font_size, font_weight);
  const float inset_y =
      host::leaf_clamp_non_neg(input.padding_y) + host::leaf_clamp_non_neg(input.border_width) * 2.0f;
  return host::leaf_measure_clamped_box(input, preferred_trigger_width(input, text.max_width),
                                        std::max(min_height, text.max_height + inset_y), policy_min_width_px(), out_w,
                                        out_h);
}

/// `measure_select_leaf` for a trigger realized by a native toolkit control: `probe(w, h)` reports
/// the real control's border-box size fitting every `for_each_trigger_label` (see
/// `host::leaf_measure_native`), floored at the policy minimum width.
template <typename Probe>
[[nodiscard]] inline bool measure_native_select_leaf(const NvLeafMeasureInput& input, host::LeafNativeHeight& last,
                                                     Probe&& probe, float& out_w, float& out_h) noexcept {
  return host::leaf_measure_native(
      input, last, policy_default_height_px(), probe,
      [&](float w, float h) {
        const float min_w = policy_min_width_px();
        return host::leaf_measure_clamped_box(input, std::max(w, min_w), h, min_w, out_w, out_h);
      },
      [&](float min_h) { return measure_select_leaf(input, out_w, out_h, min_h); });
}

template <typename Self>
[[nodiscard]] inline bool measure_native_select_leaf(
    const Self* self, bool (Self::*probe_fn)(const NvLeafMeasureInput&, float&, float&) const,
    const NvLeafMeasureInput& input, host::LeafNativeHeight& last, float& out_w, float& out_h) noexcept {
  return measure_native_select_leaf(
      input, last, [&](float& w, float& h) { return (self->*probe_fn)(input, w, h); }, out_w, out_h);
}

/// Encodes an optional zero-based option index into `payload[0]` (`kSelectNone` for `nullopt`).
[[nodiscard]] constexpr uint32_t encode_select_index(std::optional<size_t> index) noexcept {
  if (!index.has_value() || *index >= static_cast<size_t>(kSelectNone)) return kSelectNone;
  return static_cast<uint32_t>(*index);
}

/// Decodes `payload[0]` back into an optional zero-based option index (`nullopt` for `kSelectNone`).
[[nodiscard]] constexpr std::optional<size_t> decode_select_index(uint32_t word) noexcept {
  if (word == kSelectNone) return std::nullopt;
  return static_cast<size_t>(word);
}

/// Zero-copy borrowed view of one option inside a validated `nv.res.select_options` buffer.
using SelectOptionView = host::OptionView;
/// Owned copy of one decoded option for retained native widgets and paint snapshots.
using SelectOption = host::Option;
/// Zero-copy, zero-allocation validated reader over `nv.res.select_options`.
using SelectOptions = host::OptionList<kMaxSelectOptions, kMaxSelectStrBytes>;

/// Encodes `options` into canonical `nv.res.select_options` little-endian wire bytes (empty on error).
[[nodiscard]] inline std::vector<uint8_t> encode_select_options_bytes(std::span<const SelectOptionView> options) {
  return host::encode_option_list<SelectOptions>(options);
}

/// Decodes a `nv.res.select_options` byte buffer into owned `SelectOption` entries.
[[nodiscard]] inline bool decode_select_options(std::span<const uint8_t> bytes, std::vector<SelectOption>& out) {
  return host::decode_option_list<SelectOptions>(bytes, out);
}

/// Lightweight per-node paint snapshot for Qt Quick and Windows Direct2D fallback painters.
struct SelectEntry {
  std::string display_text;
  bool is_placeholder = true;
  bool disabled = false;
  bool rtl = false;
  std::optional<host::Rgba> tint;
  host::ControlStyleOverrides style;
  bool defer_to_children = false;

  friend bool operator==(const SelectEntry&, const SelectEntry&) = default;
};

/// Resolved fallback trigger geometry for `nv.select` (box + RTL-mirrored downward chevron).
struct SelectGeometry {
  host::TriggerBoxLayout box;
  bool draw_chevron = false;
  float p0x = 0.0f, p0y = 0.0f;
  float p1x = 0.0f, p1y = 0.0f;
  float p2x = 0.0f, p2y = 0.0f;
  float chevron_stroke_width = 1.5f;
};

[[nodiscard]] inline std::optional<SelectGeometry> compute_select_geometry(const SelectEntry& entry, float w,
                                                                           float h) noexcept {
  const auto box = host::compute_trigger_box_layout(
      w, h, entry.defer_to_children, entry.disabled, entry.rtl, entry.is_placeholder, entry.tint, entry.style,
      policy_corner_radius_px(), policy_padding_x_px(), policy_chevron_size_px(), 0.5f, policy_bg_color(),
      policy_border_color(), policy_text_color(), policy_placeholder_color(), policy_disabled_alpha());
  if (!box) return std::nullopt;

  SelectGeometry g{};
  g.box = *box;
  if (box->icon_size >= 4.0f) {
    const float half_w = box->icon_size * 0.32f;
    const float half_h = box->icon_size * 0.18f;
    g.draw_chevron = true;
    g.chevron_stroke_width = std::clamp(box->icon_size * 0.14f, 1.25f, 2.25f);
    g.p0x = box->icon_cx - half_w;
    g.p0y = box->icon_cy - half_h;
    g.p1x = box->icon_cx;
    g.p1y = box->icon_cy + half_h;
    g.p2x = box->icon_cx + half_w;
    g.p2y = box->icon_cy - half_h;
  }
  return g;
}

/// Fully resolved state, decoded options, and style overrides for one `nv.select` node.
struct SelectResolvedState {
  uint32_t options_resource_id = 0u;
  std::vector<SelectOption> options;
  int32_t selected_index = -1;
  std::string placeholder;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string label;
  std::optional<host::Rgba> tint;
  bool has_visual_children = false;
  host::ControlStyleOverrides style;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  [[nodiscard]] constexpr bool defer_to_children() const noexcept { return has_visual_children; }

  [[nodiscard]] std::optional<size_t> valid_selected_index() const noexcept {
    return host::valid_option_index(selected_index, options.size());
  }

  [[nodiscard]] bool is_option_disabled(size_t index) const noexcept {
    return index < options.size() && options[index].disabled;
  }

  /// Returns `(text, is_placeholder)` — selected option label when valid, else placeholder.
  [[nodiscard]] std::pair<std::string_view, bool> display_text() const noexcept {
    if (const auto idx = valid_selected_index()) {
      return {options[*idx].label, false};
    }
    return {placeholder, true};
  }

  /// Selected option label when valid, else empty string.
  [[nodiscard]] std::string_view selected_label() const noexcept {
    if (const auto idx = valid_selected_index()) return options[*idx].label;
    return {};
  }

  [[nodiscard]] SelectEntry to_paint_entry() const {
    const auto [txt, is_ph] = display_text();
    return SelectEntry{
        std::string(txt),
        is_ph,
        effective_disabled(),
        rtl,
        tint,
        style,
        has_visual_children,
    };
  }

  friend bool operator==(const SelectResolvedState&, const SelectResolvedState&) = default;
};

/// Per-node `nv.res.select_options` decoder and `ResourceBinder` subscription cache shared across
/// GTK, Qt Widgets/Quick, Windows Native, and Windows Direct2D `select` leaves.
class SelectOptionsCache : public host::OptionListCache<SelectOptions> {
 public:
  SelectOptionsCache() noexcept : OptionListCache(NV_TABLE_SELECT_OPTIONS, kSelectOptionsKind) {}
};

/// Resolves one `nv.select` node's fields, optional pre-decoded options, ancestor disabled state,
/// `Visual`/`Typography` overrides, and `has_visual_children` deferral flag into `out`.
[[nodiscard]] inline bool resolve_select_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                               const host::TableReader& select_table, uint32_t node_index,
                                               const std::vector<SelectOption>* cached_options,
                                               SelectResolvedState& out) {
  const std::optional<uint32_t> row_idx = select_table.row_of_node(node_index);
  if (!row_idx) return false;

  const host::RowRef r(&select_table, *row_idx, &NV_TABLE_SELECT_DESC);
  out = SelectResolvedState{};
  out.options_resource_id = r.bits(NV_TABLE_SELECT_OPTIONS);
  if (cached_options != nullptr) out.options = *cached_options;
  out.selected_index = r.i32(NV_TABLE_SELECT_SELECTED_INDEX);
  out.placeholder.assign(r.str(NV_TABLE_SELECT_PLACEHOLDER, scene));
  out.disabled = r.boolean(NV_TABLE_SELECT_DISABLED);
  out.label.assign(r.str(NV_TABLE_SELECT_LABEL, scene));
  out.tint = r.opt_color(NV_TABLE_SELECT_TINT);
  out.rtl = scene.is_rtl(node_index);
  out.has_visual_children = host::has_visual_children(scene, node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  host::read_control_style_overrides(scene, tables, node_index, out.style);
  return true;
}

/// Computes `NativeViewComponent::subtag` for a node carrying `nv.select`:
///   bit 0 = `has_visual_children` (`0` = native select control, `1` = child-deferral container).
[[nodiscard]] inline uint16_t select_subtag(const host::SceneReader& scene, uint32_t node_index) noexcept {
  return host::has_visual_children(scene, node_index) ? 1u : 0u;
}

/// Resource-aware per-node snapshot cache for `nv.select` fallback `PaintComponent` adapters (Windows D2D).
class SelectPaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) {
    options_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources, full);
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    SelectResolvedState resolved;
    const auto sync_owner = [&](uint32_t nid, bool) {
      const uint32_t idx = host::node_index(nid);
      if (!scene.is_live(idx) || scene.node_id(idx) != nid ||
          !resolve_select_state(scene, tables, table, idx, options_.find(nid), resolved)) {
        drop_owner(nid);
        return;
      }
      SelectEntry next = resolved.to_paint_entry();
      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const SelectEntry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept {
    options_.clear();
    entries_.clear();
  }

 private:
  SelectOptionsCache options_;
  std::unordered_map<uint32_t, SelectEntry> entries_;
};

}  // namespace nv::select
