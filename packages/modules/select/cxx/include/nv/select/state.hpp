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
/// Option flags bit 0: option is disabled and cannot be selected.
inline constexpr uint32_t kSelectOptionFlagDisabled = 1u << 0u;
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
struct SelectOptionView {
  std::string_view value;
  std::string_view label;
  bool disabled = false;

  friend constexpr bool operator==(const SelectOptionView&, const SelectOptionView&) noexcept = default;
};

/// Owned copy of one decoded option for retained native widgets and paint snapshots.
struct SelectOption {
  std::string value;
  std::string label;
  bool disabled = false;

  friend bool operator==(const SelectOption&, const SelectOption&) = default;
};

namespace detail {

[[nodiscard]] inline uint32_t read_le_u32(const uint8_t* ptr) noexcept {
  uint32_t v = 0u;
  std::memcpy(&v, ptr, sizeof(v));
  if constexpr (std::endian::native == std::endian::big) {
    v = ((v & 0x000000FFu) << 24u) | ((v & 0x0000FF00u) << 8u) | ((v & 0x00FF0000u) >> 8u) |
        ((v & 0xFF000000u) >> 24u);
  }
  return v;
}

inline void append_le_u32(std::vector<uint8_t>& out, uint32_t v) {
  out.push_back(static_cast<uint8_t>(v & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
}

[[nodiscard]] constexpr size_t padded_word_len(size_t byte_len) noexcept { return (byte_len + 3u) / 4u; }

[[nodiscard]] inline bool validate_str_block(std::span<const uint8_t> bytes, size_t& word_pos,
                                             size_t total_words) noexcept {
  if (word_pos >= total_words) return false;
  const uint32_t len = read_le_u32(bytes.data() + word_pos * 4u);
  ++word_pos;
  if (len > kMaxSelectStrBytes) return false;
  const size_t pwords = padded_word_len(len);
  if (pwords > total_words - word_pos) return false;
  const uint8_t* str_ptr = bytes.data() + word_pos * 4u;
  const size_t padded_bytes = pwords * 4u;
  for (size_t i = len; i < padded_bytes; ++i) {
    if (str_ptr[i] != 0u) return false;
  }
  if (len > 0u && nv_utf8_valid(str_ptr, len) == 0) return false;
  word_pos += pwords;
  return true;
}

[[nodiscard]] inline std::string_view read_validated_str_block(std::span<const uint8_t> bytes,
                                                               size_t& word_pos) noexcept {
  const uint32_t len = read_le_u32(bytes.data() + word_pos * 4u);
  ++word_pos;
  const char* ptr = reinterpret_cast<const char*>(bytes.data() + word_pos * 4u);
  word_pos += padded_word_len(len);
  return len > 0u ? std::string_view(ptr, len) : std::string_view{};
}

}  // namespace detail

/// Zero-copy, zero-allocation validated reader over `nv.res.select_options` little-endian words.
class SelectOptions {
 public:
  SelectOptions() noexcept = default;

  /// Strictly validates `bytes` (alignment-agnostic, 4-byte multiple, count/flags/padding/UTF-8,
  /// exact length) and returns a borrowed zero-copy view on success.
  [[nodiscard]] static std::optional<SelectOptions> from_bytes(std::span<const uint8_t> bytes) noexcept {
    if (bytes.size() < 4u || (bytes.size() % 4u) != 0u) return std::nullopt;
    const size_t total_words = bytes.size() / 4u;
    const uint32_t count = detail::read_le_u32(bytes.data());
    if (count > kMaxSelectOptions) return std::nullopt;
    size_t pos = 1u;
    for (uint32_t i = 0u; i < count; ++i) {
      if (pos >= total_words) return std::nullopt;
      const uint32_t flags = detail::read_le_u32(bytes.data() + pos * 4u);
      if ((flags & ~kSelectOptionFlagDisabled) != 0u) return std::nullopt;
      ++pos;
      if (!detail::validate_str_block(bytes, pos, total_words) ||
          !detail::validate_str_block(bytes, pos, total_words)) {
        return std::nullopt;
      }
    }
    if (pos != total_words) return std::nullopt;
    return SelectOptions(bytes, count);
  }

  /// Validates a slice of little-endian `u32` words.
  [[nodiscard]] static std::optional<SelectOptions> from_words(std::span<const uint32_t> words) noexcept {
    if (words.size() > std::numeric_limits<size_t>::max() / 4u) return std::nullopt;
    return from_bytes(std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(words.data()), words.size() * 4u));
  }

  [[nodiscard]] size_t size() const noexcept { return count_; }
  [[nodiscard]] bool empty() const noexcept { return count_ == 0u; }

  /// Zero-copy random access by index (`nullopt` when `index >= size()`).
  [[nodiscard]] std::optional<SelectOptionView> get(size_t index) const noexcept {
    if (index >= count_) return std::nullopt;
    size_t pos = 1u;
    for (size_t i = 0u; i < index; ++i) {
      ++pos;  // flags
      const uint32_t vlen = detail::read_le_u32(bytes_.data() + pos * 4u);
      pos += 1u + detail::padded_word_len(vlen);
      const uint32_t llen = detail::read_le_u32(bytes_.data() + pos * 4u);
      pos += 1u + detail::padded_word_len(llen);
    }
    const uint32_t flags = detail::read_le_u32(bytes_.data() + pos * 4u);
    ++pos;
    const std::string_view value = detail::read_validated_str_block(bytes_, pos);
    const std::string_view label = detail::read_validated_str_block(bytes_, pos);
    return SelectOptionView{value, label, (flags & kSelectOptionFlagDisabled) != 0u};
  }

  /// Zero-allocation forward traversal visiting every `SelectOptionView` in order.
  template <class Fn>
  void for_each(Fn&& fn) const {
    size_t pos = 1u;
    for (size_t i = 0u; i < count_; ++i) {
      const uint32_t flags = detail::read_le_u32(bytes_.data() + pos * 4u);
      ++pos;
      const std::string_view value = detail::read_validated_str_block(bytes_, pos);
      const std::string_view label = detail::read_validated_str_block(bytes_, pos);
      fn(SelectOptionView{value, label, (flags & kSelectOptionFlagDisabled) != 0u});
    }
  }

 private:
  SelectOptions(std::span<const uint8_t> bytes, size_t count) noexcept : bytes_(bytes), count_(count) {}

  std::span<const uint8_t> bytes_;
  size_t count_ = 0u;
};

/// Encodes `options` into canonical `nv.res.select_options` little-endian wire bytes (empty on error).
[[nodiscard]] inline std::vector<uint8_t> encode_select_options_bytes(std::span<const SelectOptionView> options) {
  std::vector<uint8_t> out;
  if (options.size() > kMaxSelectOptions) return out;
  detail::append_le_u32(out, static_cast<uint32_t>(options.size()));
  const auto push_str = [&](std::string_view s) -> bool {
    if (s.size() > kMaxSelectStrBytes) return false;
    if (!s.empty() && nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), static_cast<uint32_t>(s.size())) == 0) {
      return false;
    }
    detail::append_le_u32(out, static_cast<uint32_t>(s.size()));
    out.insert(out.end(), reinterpret_cast<const uint8_t*>(s.data()),
               reinterpret_cast<const uint8_t*>(s.data()) + s.size());
    const size_t pad = (4u - (s.size() % 4u)) % 4u;
    out.insert(out.end(), pad, 0u);
    return true;
  };
  for (const auto& opt : options) {
    detail::append_le_u32(out, opt.disabled ? kSelectOptionFlagDisabled : 0u);
    if (!push_str(opt.value) || !push_str(opt.label)) {
      out.clear();
      return out;
    }
  }
  return out;
}

/// Decodes a `nv.res.select_options` byte buffer into owned `SelectOption` entries.
[[nodiscard]] inline bool decode_select_options(std::span<const uint8_t> bytes, std::vector<SelectOption>& out) {
  out.clear();
  const auto view = SelectOptions::from_bytes(bytes);
  if (!view) return false;
  out.reserve(view->size());
  view->for_each([&](SelectOptionView opt) {
    out.push_back(SelectOption{std::string(opt.value), std::string(opt.label), opt.disabled});
  });
  return true;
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
    if (selected_index < 0) return std::nullopt;
    const auto idx = static_cast<size_t>(selected_index);
    return idx < options.size() ? std::optional<size_t>(idx) : std::nullopt;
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
class SelectOptionsCache {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      entries_.erase(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t res_id = table.resource(*row, NV_TABLE_SELECT_OPTIONS).value_or(0u);
      binder.set_one(nid, res_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Cached& c = it->second;
      if (inserted || c.resource_id != res_id || force_reread) {
        c.resource_id = res_id;
        const std::span<const uint8_t> bytes = resources.get(res_id, kSelectOptionsKind);
        if (inserted || !std::ranges::equal(bytes, c.raw_bytes)) {
          c.raw_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_select_options(c.raw_bytes, c.options);
        }
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const std::vector<SelectOption>* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second.options;
  }

  void erase(uint32_t node_id) { entries_.erase(node_id); }
  void clear() noexcept { entries_.clear(); }

 private:
  struct Cached {
    uint32_t resource_id = 0u;
    std::vector<uint8_t> raw_bytes;
    std::vector<SelectOption> options;
  };
  std::unordered_map<uint32_t, Cached> entries_;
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
