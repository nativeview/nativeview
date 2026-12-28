// Shared cross-platform canvas text highlight wire codec, light/dark color policy, canonical touch
// drag handle geometry, UTF-8 <-> UTF-16 offset mapping, and generation-safe multi-node drag /
// keyboard selection state machine for Qt and Windows canvas hosts (single-sourced with
// `nativeview-layout`).
#pragma once

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/api.h>
#include <nv/host/scene_reader.hpp>
#include <nv/host/xxh64.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nv::host {

inline constexpr Key64 kTextHighlightsResKind = Key64{NV_TABLE_VISUAL_TEXT_HIGHLIGHTS_RESOURCE_KIND};

inline constexpr uint8_t kTextHighlightKindSelection = 0u;
inline constexpr uint8_t kTextHighlightKindFindPassive = 1u;
inline constexpr uint8_t kTextHighlightKindFindActive = 2u;

inline constexpr uint8_t kTextHighlightFlagStartHandle = 1u << 0u;
inline constexpr uint8_t kTextHighlightFlagEndHandle = 1u << 1u;
inline constexpr uint8_t kTextHighlightFlagDarkScheme = 1u << 2u;

inline constexpr float kSelectionHandleKnobRadius = 5.5f;
inline constexpr float kSelectionHandleStemWidth = 2.0f;
inline constexpr float kSelectionHandleHitRadius = 18.0f;

// Canonical packed RGBA8888 (R | G<<8 | B<<16 | A<<24) matching `nativeview_abi::ColorRgba`.
inline constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a) noexcept {
  return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) |
         (static_cast<uint32_t>(b) << 16u) | (static_cast<uint32_t>(a) << 24u);
}

inline constexpr uint32_t kSelectionFillLight = pack_rgba(10u, 132u, 255u, 66u);
inline constexpr uint32_t kSelectionFillDark = pack_rgba(64u, 156u, 255u, 96u);
inline constexpr uint32_t kSelectionHandleLight = pack_rgba(0u, 122u, 255u, 255u);
inline constexpr uint32_t kSelectionHandleDark = pack_rgba(10u, 132u, 255u, 255u);
inline constexpr uint32_t kFindPassiveFillLight = pack_rgba(255u, 214u, 10u, 115u);
inline constexpr uint32_t kFindPassiveFillDark = pack_rgba(255u, 214u, 10u, 92u);
inline constexpr uint32_t kFindActiveFillLight = pack_rgba(255u, 149u, 0u, 178u);
inline constexpr uint32_t kFindActiveFillDark = pack_rgba(255u, 159u, 10u, 168u);

struct TextHighlightSpan {
  uint32_t start_byte = 0u;
  uint32_t end_byte = 0u;
  uint8_t kind = kTextHighlightKindSelection;
  uint8_t flags = 0u;
  uint32_t color = 0u;

  [[nodiscard]] constexpr bool show_start_handle() const noexcept {
    return (flags & kTextHighlightFlagStartHandle) != 0u;
  }
  [[nodiscard]] constexpr bool show_end_handle() const noexcept {
    return (flags & kTextHighlightFlagEndHandle) != 0u;
  }
  [[nodiscard]] constexpr bool is_dark() const noexcept {
    return (flags & kTextHighlightFlagDarkScheme) != 0u;
  }
  friend bool operator==(const TextHighlightSpan&, const TextHighlightSpan&) = default;
};

[[nodiscard]] inline constexpr uint32_t resolve_highlight_color(uint8_t kind, uint32_t explicit_rgba,
                                                                bool dark) noexcept {
  if (explicit_rgba != 0u) return explicit_rgba;
  switch (kind) {
    case kTextHighlightKindSelection: return dark ? kSelectionFillDark : kSelectionFillLight;
    case kTextHighlightKindFindPassive: return dark ? kFindPassiveFillDark : kFindPassiveFillLight;
    case kTextHighlightKindFindActive: return dark ? kFindActiveFillDark : kFindActiveFillLight;
    default: return dark ? kSelectionFillDark : kSelectionFillLight;
  }
}

[[nodiscard]] inline constexpr uint32_t selection_handle_color(bool dark) noexcept {
  return dark ? kSelectionHandleDark : kSelectionHandleLight;
}

/// Decodes `nv.res.text_highlights` wire bytes into `out` (returns `false` on invalid payload).
inline bool decode_text_highlights(std::span<const uint8_t> bytes, std::vector<TextHighlightSpan>& out) {
  out.clear();
  if (bytes.size() < 4u || (bytes.size() & 3u) != 0u) return false;
  const uint32_t count = nv_load_u32_le(bytes.data());
  if (count > 4096u || bytes.size() != static_cast<size_t>(1u + count * 4u) * 4u) return false;
  out.reserve(count);
  for (uint32_t i = 0u; i < count; ++i) {
    const uint8_t* base = bytes.data() + static_cast<size_t>(1u + i * 4u) * 4u;
    const uint32_t start = nv_load_u32_le(base + 0u);
    const uint32_t end = nv_load_u32_le(base + 4u);
    const uint32_t meta = nv_load_u32_le(base + 8u);
    const uint32_t color = nv_load_u32_le(base + 12u);
    const uint8_t kind = static_cast<uint8_t>(meta & 0xFFu);
    if (kind > kTextHighlightKindFindActive || (meta >> 16u) != 0u) {
      out.clear();
      return false;
    }
    out.push_back(TextHighlightSpan{start, end, kind, static_cast<uint8_t>((meta >> 8u) & 0xFFu), color});
  }
  return true;
}

/// Reads `Visual::text_highlights` resource id for live node slot `index` (`0` when absent).
[[nodiscard]] inline uint32_t read_text_highlight_res(const SceneReader& scene, uint32_t index) noexcept {
  const std::optional<TableReader> tbl = scene.find_table(Key64{NV_TABLE_VISUAL_KEY});
  if (!tbl) return 0u;
  const uint32_t owner_id = scene.node_id(index);
  if (owner_id == 0u) return 0u;
  const std::optional<uint32_t> row = tbl->row_of(owner_id);
  if (!row) return 0u;
  return tbl->bits(*row, NV_TABLE_VISUAL_TEXT_HIGHLIGHTS).value_or(0u);
}

struct HighlightRect {
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;
};

struct SelectionHandleGeom {
  bool is_start = true;
  float x = 0.0f;
  float top_y = 0.0f;
  float bottom_y = 0.0f;
  float knob_cx = 0.0f;
  float knob_cy = 0.0f;
  float knob_radius = kSelectionHandleKnobRadius;
  float stem_width = kSelectionHandleStemWidth;
  bool rtl = false;
};

struct SelectionHandles {
  bool has_start = false;
  bool has_end = false;
  SelectionHandleGeom start{};
  SelectionHandleGeom end{};
};

/// Single-sourced touch handle placement from explicit logical endpoint carets (supports mixed
/// bidi runs independently of merged visual box order).
[[nodiscard]] inline SelectionHandles compute_selection_handles_at(float start_x, float start_top, float start_bottom,
                                                                   bool start_rtl, float end_x, float end_top,
                                                                   float end_bottom, bool end_rtl, bool show_start,
                                                                   bool show_end) noexcept {
  SelectionHandles out{};
  constexpr float r = kSelectionHandleKnobRadius;
  constexpr float sw = kSelectionHandleStemWidth;
  if (show_start) {
    out.has_start = true;
    out.start = SelectionHandleGeom{true, start_x, start_top, start_bottom, start_x, start_top - r, r, sw, start_rtl};
  }
  if (show_end) {
    out.has_end = true;
    out.end = SelectionHandleGeom{false, end_x, end_top, end_bottom, end_x, end_bottom + r, r, sw, end_rtl};
  }
  return out;
}

/// Single-sourced touch handle placement from line-ordered highlight boxes.
[[nodiscard]] inline SelectionHandles compute_selection_handles(std::span<const HighlightRect> rects,
                                                                bool start_rtl, bool end_rtl,
                                                                bool show_start, bool show_end) noexcept {
  if (rects.empty()) return SelectionHandles{};
  const HighlightRect& first = rects.front();
  const HighlightRect& last = rects.back();
  const float sx = start_rtl ? (first.x + first.width) : first.x;
  const float ex = end_rtl ? last.x : (last.x + last.width);
  return compute_selection_handles_at(sx, first.y, first.y + first.height, start_rtl, ex, last.y,
                                      last.y + last.height, end_rtl, show_start, show_end);
}

/// Returns `true` when content-local `(lx, ly)` lands within touch-slop of `h`.
[[nodiscard]] inline bool hit_test_selection_handle(const SelectionHandleGeom& h, float lx, float ly) noexcept {
  if (!std::isfinite(lx) || !std::isfinite(ly)) return false;
  const float dx = lx - h.knob_cx;
  const float dy = ly - h.knob_cy;
  if (dx * dx + dy * dy <= kSelectionHandleHitRadius * kSelectionHandleHitRadius) return true;
  const float cy = std::clamp(ly, h.top_y, h.bottom_y);
  return std::fabs(lx - h.x) <= kSelectionHandleHitRadius * 0.65f &&
         std::fabs(ly - cy) <= kSelectionHandleHitRadius * 0.5f;
}

/// Clamps `byte_off` to a valid UTF-8 code-point start boundary within `utf8`.
[[nodiscard]] inline uint32_t clamp_utf8_boundary(std::string_view utf8, uint32_t byte_off) noexcept {
  size_t off = std::min<size_t>(byte_off, utf8.size());
  while (off > 0u && off < utf8.size() && (static_cast<uint8_t>(utf8[off]) & 0xC0u) == 0x80u) {
    --off;
  }
  return static_cast<uint32_t>(off);
}

/// Decodes one UTF-8 scalar at `pos` (clamped), returning `(codepoint, next_byte)`.
[[nodiscard]] inline std::pair<uint32_t, size_t> decode_utf8_at(std::string_view s, size_t pos) noexcept {
  if (pos >= s.size()) return {0u, s.size()};
  const uint8_t b0 = static_cast<uint8_t>(s[pos]);
  if (b0 < 0x80u) return {b0, pos + 1u};
  if ((b0 & 0xE0u) == 0xC0u && pos + 1u < s.size()) {
    const uint32_t cp = ((b0 & 0x1Fu) << 6u) | (static_cast<uint8_t>(s[pos + 1u]) & 0x3Fu);
    return {cp, pos + 2u};
  }
  if ((b0 & 0xF0u) == 0xE0u && pos + 2u < s.size()) {
    const uint32_t cp = ((b0 & 0x0Fu) << 12u) | ((static_cast<uint8_t>(s[pos + 1u]) & 0x3Fu) << 6u) |
                        (static_cast<uint8_t>(s[pos + 2u]) & 0x3Fu);
    return {cp, pos + 3u};
  }
  if ((b0 & 0xF8u) == 0xF0u && pos + 3u < s.size()) {
    const uint32_t cp = ((b0 & 0x07u) << 18u) | ((static_cast<uint8_t>(s[pos + 1u]) & 0x3Fu) << 12u) |
                        ((static_cast<uint8_t>(s[pos + 2u]) & 0x3Fu) << 6u) |
                        (static_cast<uint8_t>(s[pos + 3u]) & 0x3Fu);
    return {cp, pos + 4u};
  }
  return {0xFFFDu, pos + 1u};
}

/// Resolves effective dark color scheme by walking `Visual::color_scheme` up from `start_index`
/// (`Dark` -> true, `Light` -> false, `Auto` -> inherit; fallback `scene.facts().color_scheme()`).
[[nodiscard]] inline bool resolve_node_is_dark(const SceneReader& scene, uint32_t start_index) noexcept {
  const bool fallback = scene.facts().color_scheme() == NV_COLOR_SCHEME_DARK;
  const std::optional<TableReader> vis = scene.find_table(Key64{NV_TABLE_VISUAL_KEY});
  if (!vis.has_value()) return fallback;
  uint32_t cur = start_index;
  for (uint32_t hops = 0u, cap = scene.node_capacity(); hops < cap; ++hops) {
    const NvNodeRow* row = scene.row(cur);
    if (row == nullptr || (row->flags & NV_NODE_ROW_FLAG_LIVE) == 0u) break;
    if (const auto r = vis->row_of_node(cur); r.has_value()) {
      if (const auto cs = vis->bits(*r, NV_TABLE_VISUAL_COLOR_SCHEME); cs.has_value()) {
        if (*cs == NV_COLOR_SCHEME_HINT_DARK) return true;
        if (*cs == NV_COLOR_SCHEME_HINT_LIGHT) return false;
      }
    }
    if (row->parent == 0u) break;
    const uint32_t pidx = node_index(row->parent);
    if (pidx == cur) break;
    cur = pidx;
  }
  return fallback;
}

/// Returns the nearest enclosing `DebugId::slot == "selection-area"` ancestor's `NodeId` (or `0u`).
[[nodiscard]] inline uint32_t enclosing_selection_area_id(const SceneReader& scene, uint32_t start_index) noexcept {
  const std::optional<TableReader> dbg = scene.find_table(Key64{NV_TABLE_DEBUG_ID_KEY});
  if (!dbg.has_value()) return 0u;
  const std::string_view slab = scene.text_slab();
  uint32_t cur = start_index;
  for (uint32_t hops = 0u, cap = scene.node_capacity(); hops < cap; ++hops) {
    const NvNodeRow* row = scene.row(cur);
    if (row == nullptr || (row->flags & NV_NODE_ROW_FLAG_LIVE) == 0u) break;
    if (const auto r = dbg->row_of(scene.node_id(cur)); r.has_value()) {
      const NvDebugIdRow d = nv_decode_debug_id_row(*dbg, *r);
      if (d.slot_len == 14u && static_cast<size_t>(d.slot_offset) + d.slot_len <= slab.size() &&
          slab.substr(d.slot_offset, d.slot_len) == "selection-area") {
        return scene.node_id(cur);
      }
    }
    if (row->parent == 0u) break;
    const uint32_t pidx = node_index(row->parent);
    if (pidx == cur) break;
    cur = pidx;
  }
  return 0u;
}

[[nodiscard]] inline bool is_grapheme_extend_cp(uint32_t cp) noexcept {
  return (cp >= 0x0300u && cp <= 0x036Fu) || (cp >= 0x0591u && cp <= 0x05BDu) || cp == 0x05BFu ||
         cp == 0x05C1u || cp == 0x05C2u || cp == 0x05C4u || cp == 0x05C5u || cp == 0x05C7u ||
         (cp >= 0x064Bu && cp <= 0x065Fu) || cp == 0x0670u || (cp >= 0x0900u && cp <= 0x0903u) ||
         (cp >= 0x093Au && cp <= 0x094Fu) || (cp >= 0x0951u && cp <= 0x0957u) || cp == 0x0E31u ||
         (cp >= 0x0E34u && cp <= 0x0E3Au) || (cp >= 0x0E47u && cp <= 0x0E4Eu) ||
         (cp >= 0x1AB0u && cp <= 0x1AFFu) || (cp >= 0x1DC0u && cp <= 0x1DFFu) ||
         (cp >= 0x20D0u && cp <= 0x20FFu) || (cp >= 0xFE00u && cp <= 0xFE0Fu) ||
         (cp >= 0xFE20u && cp <= 0xFE2Fu) || (cp >= 0x1F3FBu && cp <= 0x1F3FFu) ||
         (cp >= 0xE0100u && cp <= 0xE01EFu) || cp == 0x200Du;
}

[[nodiscard]] inline bool is_regional_indicator_cp(uint32_t cp) noexcept { return cp >= 0x1F1E6u && cp <= 0x1F1FFu; }

/// Steps forward one extended grapheme cluster (CRLF, RI flag pairs, combining marks, VS, ZWJ).
[[nodiscard]] inline uint32_t step_grapheme_right(std::string_view utf8, uint32_t byte_off) noexcept {
  size_t pos = clamp_utf8_boundary(utf8, byte_off);
  if (pos >= utf8.size()) return static_cast<uint32_t>(utf8.size());
  const auto [cp0, next0] = decode_utf8_at(utf8, pos);
  pos = next0;
  if (cp0 == '\r' && pos < utf8.size() && utf8[pos] == '\n') return static_cast<uint32_t>(pos + 1u);
  if (is_regional_indicator_cp(cp0) && pos < utf8.size()) {
    const auto [cp1, next1] = decode_utf8_at(utf8, pos);
    if (is_regional_indicator_cp(cp1)) pos = next1;
  }
  bool prev_zwj = (cp0 == 0x200Du);
  while (pos < utf8.size()) {
    const auto [cp, next] = decode_utf8_at(utf8, pos);
    if (prev_zwj || is_grapheme_extend_cp(cp)) { pos = next; prev_zwj = (cp == 0x200Du); continue; }
    break;
  }
  return static_cast<uint32_t>(pos);
}

/// Steps backward one extended grapheme cluster.
[[nodiscard]] inline uint32_t step_grapheme_left(std::string_view utf8, uint32_t byte_off) noexcept {
  const uint32_t target = clamp_utf8_boundary(utf8, byte_off);
  if (target == 0u) return 0u;
  uint32_t prev = 0u;
  uint32_t cur = 0u;
  while (cur < target) {
    prev = cur;
    cur = step_grapheme_right(utf8, cur);
    if (cur == prev) break;
  }
  return prev;
}

/// Converts a UTF-8 byte offset inside `utf8` to its UTF-16 code-unit index (clamped).
[[nodiscard]] inline uint32_t utf8_byte_to_utf16_index(std::string_view utf8, uint32_t byte_off) noexcept {
  const size_t limit = std::min<size_t>(byte_off, utf8.size());
  uint32_t u16 = 0u;
  size_t i = 0u;
  while (i < limit) {
    const uint8_t b = static_cast<uint8_t>(utf8[i]);
    if (b < 0x80u) { ++i; ++u16; }
    else if ((b & 0xE0u) == 0xC0u) { i = std::min(limit, i + 2u); ++u16; }
    else if ((b & 0xF0u) == 0xE0u) { i = std::min(limit, i + 3u); ++u16; }
    else if ((b & 0xF8u) == 0xF0u) { i = std::min(limit, i + 4u); u16 += 2u; }
    else { ++i; ++u16; }
  }
  return u16;
}

/// Converts a UTF-16 code-unit index inside `utf8` back to a UTF-8 byte offset.
[[nodiscard]] inline uint32_t utf16_index_to_utf8_byte(std::string_view utf8, uint32_t u16_target) noexcept {
  uint32_t u16 = 0u;
  size_t i = 0u;
  while (i < utf8.size() && u16 < u16_target) {
    const uint8_t b = static_cast<uint8_t>(utf8[i]);
    if (b < 0x80u) { ++i; ++u16; }
    else if ((b & 0xE0u) == 0xC0u) { i = std::min(utf8.size(), i + 2u); ++u16; }
    else if ((b & 0xF0u) == 0xE0u) { i = std::min(utf8.size(), i + 3u); ++u16; }
    else if ((b & 0xF8u) == 0xF0u) { i = std::min(utf8.size(), i + 4u); u16 += 2u; }
    else { ++i; ++u16; }
  }
  return clamp_utf8_boundary(utf8, static_cast<uint32_t>(i));
}

/// One selectable canvas text node snapshot for host-side drag-to-select & keyboard extension.
struct SelectableTextNode {
  uint32_t node_id = 0u;
  std::string text;
  uint8_t user_select = NV_USER_SELECT_AUTO;

  [[nodiscard]] bool is_selectable() const noexcept {
    return user_select == NV_USER_SELECT_TEXT || user_select == NV_USER_SELECT_ALL;
  }
};

struct CanvasSelectionEndpoint {
  uint32_t node_id = 0u;
  uint32_t byte_offset = 0u;

  friend bool operator==(const CanvasSelectionEndpoint&, const CanvasSelectionEndpoint&) = default;
};

/// Generation-safe multi-node canvas text selection state machine shared by Qt and Windows hosts.
/// Endpoints store live generation-tagged `node_id`s (never raw vector indices), eliminating stale
/// index OOB reads across scene mutations.
class CanvasTextSelection {
 public:
  void clear() noexcept {
    has_selection_ = false; dragging_ = false; handle_drag_ = false; touch_handles_ = false;
    click_count_ = 0u; granularity_ = 0u; handle_offset_x_ = 0.0f; handle_offset_y_ = 0.0f;
  }
  void sync_scene_epoch(uint32_t epoch) noexcept {
    if (scene_epoch_ != epoch) { clear(); scope_id_ = 0u; scene_epoch_ = epoch; }
  }
  [[nodiscard]] uint32_t scope_id() const noexcept { return scope_id_; }
  void set_scope_id(uint32_t id) noexcept { scope_id_ = id; }

  [[nodiscard]] bool active() const noexcept { return has_selection_ && !(anchor_ == focus_); }
  [[nodiscard]] bool has_anchor() const noexcept { return has_selection_; }
  [[nodiscard]] bool dragging() const noexcept { return dragging_; }
  [[nodiscard]] bool dragging_handle() const noexcept { return dragging_ && handle_drag_; }
  [[nodiscard]] bool touch_handles() const noexcept { return touch_handles_; }
  [[nodiscard]] std::pair<float, float> adjust_drag_point(float x, float y) const noexcept {
    return handle_drag_ ? std::make_pair(x - handle_offset_x_, y - handle_offset_y_) : std::make_pair(x, y);
  }

  bool begin_press(const std::vector<SelectableTextNode>& nodes, uint32_t node_idx, uint32_t byte_off,
                   uint64_t ts_us, float x, float y, bool is_touch, bool shift_extend = false) noexcept {
    if (node_idx >= nodes.size() || !nodes[node_idx].is_selectable()) {
      const bool had = has_selection_; clear(); return had;
    }
    const auto& n = nodes[node_idx];
    const uint32_t clamped = clamp_utf8_boundary(n.text, byte_off);
    if (shift_extend && has_selection_ && find_node_index(nodes, anchor_.node_id).has_value()) {
      touch_handles_ = is_touch; dragging_ = true; handle_drag_ = false; granularity_ = 0u;
      focus_ = CanvasSelectionEndpoint{n.node_id, clamped}; return true;
    }
    const bool consecutive = (ts_us > last_press_us_ && (ts_us - last_press_us_) <= 450000ULL) &&
                             std::fabs(x - last_x_) <= 6.0f && std::fabs(y - last_y_) <= 6.0f &&
                             last_node_id_ == n.node_id;
    click_count_ = consecutive ? std::min<uint32_t>(click_count_ + 1u, 3u) : 1u;
    last_press_us_ = ts_us; last_x_ = x; last_y_ = y; last_node_id_ = n.node_id;
    touch_handles_ = is_touch; has_selection_ = true; dragging_ = true; handle_drag_ = false;
    if (n.user_select == NV_USER_SELECT_ALL || click_count_ >= 3u) {
      granularity_ = 2u; origin_start_ = {n.node_id, 0u}; origin_end_ = {n.node_id, static_cast<uint32_t>(n.text.size())};
    } else if (click_count_ == 2u) {
      granularity_ = 1u; const auto [ws, we] = word_bounds(n.text, clamped);
      origin_start_ = {n.node_id, ws}; origin_end_ = {n.node_id, we};
    } else {
      granularity_ = 0u; origin_start_ = {n.node_id, clamped}; origin_end_ = origin_start_;
    }
    anchor_ = origin_start_; focus_ = origin_end_;
    return true;
  }

  /// Begins dragging the start (`is_start = true`) or end (`is_start = false`) touch handle.
  bool begin_handle_drag(const std::vector<SelectableTextNode>& nodes, bool is_start,
                         float offset_x = 0.0f, float offset_y = 0.0f) noexcept {
    const auto ord = ordered_indices(nodes);
    if (!ord) return false;
    const auto [si, so, ei, eo] = *ord;
    const CanvasSelectionEndpoint start_ep{nodes[si].node_id, so}, end_ep{nodes[ei].node_id, eo};
    anchor_ = is_start ? end_ep : start_ep; focus_ = is_start ? start_ep : end_ep;
    dragging_ = true; handle_drag_ = true; touch_handles_ = true;
    handle_offset_x_ = offset_x; handle_offset_y_ = offset_y;
    return true;
  }

  bool update_drag(const std::vector<SelectableTextNode>& nodes, uint32_t node_idx, uint32_t byte_off) noexcept {
    if (!dragging_ || node_idx >= nodes.size() || !nodes[node_idx].is_selectable()) return false;
    const auto& n = nodes[node_idx];
    const uint32_t clamped = clamp_utf8_boundary(n.text, byte_off);
    const std::optional<uint32_t> anc_idx = find_node_index(nodes, anchor_.node_id);
    if (!anc_idx) { clear(); return true; }
    if (handle_drag_ || granularity_ == 0u) {
      const uint32_t off = n.user_select == NV_USER_SELECT_ALL
                               ? (node_idx < *anc_idx ? 0u : static_cast<uint32_t>(n.text.size()))
                               : clamped;
      const CanvasSelectionEndpoint next{n.node_id, off};
      if (next == focus_) return false;
      focus_ = next; return true;
    }
    const std::optional<uint32_t> orig_idx = find_node_index(nodes, origin_start_.node_id);
    if (!orig_idx) return false;
    const bool before_origin = node_idx < *orig_idx || (node_idx == *orig_idx && clamped < origin_start_.byte_offset);
    if (granularity_ == 1u && n.user_select != NV_USER_SELECT_ALL) {
      const auto [ws, we] = word_bounds(n.text, clamped);
      anchor_ = before_origin ? origin_end_ : origin_start_;
      focus_ = CanvasSelectionEndpoint{n.node_id, before_origin ? ws : we};
    } else {
      anchor_ = before_origin ? origin_end_ : origin_start_;
      focus_ = CanvasSelectionEndpoint{n.node_id, before_origin ? 0u : static_cast<uint32_t>(n.text.size())};
    }
    return true;
  }

  void end_drag() noexcept { dragging_ = false; handle_drag_ = false; handle_offset_x_ = 0.0f; handle_offset_y_ = 0.0f; }

  bool select_all(const std::vector<SelectableTextNode>& nodes) noexcept {
    uint32_t first = UINT32_MAX, last = UINT32_MAX;
    for (uint32_t i = 0u; i < nodes.size(); ++i) {
      if (!nodes[i].is_selectable()) continue;
      if (first == UINT32_MAX) first = i;
      last = i;
    }
    if (first == UINT32_MAX) return false;
    has_selection_ = true; dragging_ = false; handle_drag_ = false;
    anchor_ = CanvasSelectionEndpoint{nodes[first].node_id, 0u};
    focus_ = CanvasSelectionEndpoint{nodes[last].node_id, static_cast<uint32_t>(nodes[last].text.size())};
    return true;
  }

  bool extend_shift_arrow(const std::vector<SelectableTextNode>& nodes, std::string_view key) noexcept {
    if (!has_selection_) return false;
    const std::optional<uint32_t> fi_opt = find_node_index(nodes, focus_.node_id);
    if (!fi_opt) {
      clear();
      return true;
    }
    const uint32_t fi = *fi_opt;
    const std::string_view cur = nodes[fi].text;
    const uint32_t cur_off = clamp_utf8_boundary(cur, focus_.byte_offset);
    if (key == "ArrowLeft") {
      if (cur_off > 0u) { focus_.byte_offset = step_grapheme_left(cur, cur_off); return true; }
      for (uint32_t i = fi; i > 0u; --i) {
        if (nodes[i - 1u].is_selectable()) { focus_ = {nodes[i - 1u].node_id, static_cast<uint32_t>(nodes[i - 1u].text.size())}; return true; }
      }
    } else if (key == "ArrowRight") {
      if (cur_off < cur.size()) { focus_.byte_offset = step_grapheme_right(cur, cur_off); return true; }
      for (uint32_t i = fi + 1u; i < nodes.size(); ++i) {
        if (nodes[i].is_selectable()) { focus_ = {nodes[i].node_id, 0u}; return true; }
      }
    } else if (key == "ArrowUp") {
      for (uint32_t i = fi; i > 0u; --i) {
        if (nodes[i - 1u].is_selectable()) { focus_ = {nodes[i - 1u].node_id, clamp_utf8_boundary(nodes[i - 1u].text, cur_off)}; return true; }
      }
      focus_.byte_offset = 0u; return true;
    } else if (key == "ArrowDown") {
      for (uint32_t i = fi + 1u; i < nodes.size(); ++i) {
        if (nodes[i].is_selectable()) { focus_ = {nodes[i].node_id, clamp_utf8_boundary(nodes[i].text, cur_off)}; return true; }
      }
      focus_.byte_offset = static_cast<uint32_t>(cur.size()); return true;
    } else if (key == "Home") { focus_.byte_offset = 0u; return true; }
    else if (key == "End") { focus_.byte_offset = static_cast<uint32_t>(cur.size()); return true; }
    return false;
  }

  [[nodiscard]] std::string selected_text(const std::vector<SelectableTextNode>& nodes) const {
    const auto ord = ordered_indices(nodes);
    if (!ord) return {};
    const auto [si, so, ei, eo] = *ord;
    std::string out;
    bool wrote = false;
    for (uint32_t i = si; i <= ei && i < nodes.size(); ++i) {
      if (!nodes[i].is_selectable()) continue;
      const std::string_view t = nodes[i].text;
      const uint32_t s = i == si ? clamp_utf8_boundary(t, so) : 0u;
      const uint32_t e = i == ei ? clamp_utf8_boundary(t, eo) : static_cast<uint32_t>(t.size());
      if (s > e) continue;
      if (wrote) out.push_back('\n');
      out.append(t.substr(s, e - s));
      wrote = true;
    }
    return out;
  }

  /// Returns an active selection highlight span for `node_id` (if selected).
  [[nodiscard]] std::optional<TextHighlightSpan> span_for_node(const std::vector<SelectableTextNode>& nodes,
                                                               uint32_t node_id, bool dark) const noexcept {
    const auto ord = ordered_indices(nodes);
    if (!ord) return std::nullopt;
    const auto [si, so, ei, eo] = *ord;
    uint32_t first_sel = UINT32_MAX, last_sel = UINT32_MAX, target_idx = UINT32_MAX;
    for (uint32_t i = si; i <= ei && i < nodes.size(); ++i) {
      if (!nodes[i].is_selectable()) continue;
      if (first_sel == UINT32_MAX) first_sel = i;
      last_sel = i;
      if (nodes[i].node_id == node_id) target_idx = i;
    }
    if (target_idx == UINT32_MAX) return std::nullopt;
    const std::string_view t = nodes[target_idx].text;
    const uint32_t s = target_idx == si ? clamp_utf8_boundary(t, so) : 0u;
    const uint32_t e = target_idx == ei ? clamp_utf8_boundary(t, eo) : static_cast<uint32_t>(t.size());
    if (s >= e) return std::nullopt;
    uint8_t flags = dark ? kTextHighlightFlagDarkScheme : 0u;
    if (touch_handles_ && target_idx == first_sel) flags |= kTextHighlightFlagStartHandle;
    if (touch_handles_ && target_idx == last_sel) flags |= kTextHighlightFlagEndHandle;
    return TextHighlightSpan{s, e, kTextHighlightKindSelection, flags, 0u};
  }

 private:
  struct OrderedRange {
    uint32_t start_idx;
    uint32_t start_off;
    uint32_t end_idx;
    uint32_t end_off;
  };

  [[nodiscard]] static std::optional<uint32_t> find_node_index(const std::vector<SelectableTextNode>& nodes,
                                                               uint32_t node_id) noexcept {
    for (uint32_t i = 0u; i < nodes.size(); ++i) {
      if (nodes[i].node_id == node_id) return i;
    }
    return std::nullopt;
  }

  [[nodiscard]] std::optional<OrderedRange> ordered_indices(
      const std::vector<SelectableTextNode>& nodes) const noexcept {
    if (!has_selection_) return std::nullopt;
    const std::optional<uint32_t> ai = find_node_index(nodes, anchor_.node_id);
    const std::optional<uint32_t> fi = find_node_index(nodes, focus_.node_id);
    if (!ai || !fi) return std::nullopt;
    const uint32_t ao = clamp_utf8_boundary(nodes[*ai].text, anchor_.byte_offset);
    const uint32_t fo = clamp_utf8_boundary(nodes[*fi].text, focus_.byte_offset);
    if (*ai == *fi && ao == fo) return std::nullopt;
    if (*ai < *fi || (*ai == *fi && ao <= fo)) {
      return OrderedRange{*ai, ao, *fi, fo};
    }
    return OrderedRange{*fi, fo, *ai, ao};
  }

  static bool is_word_byte(unsigned char c) noexcept {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c >= 0x80u;
  }

  static std::pair<uint32_t, uint32_t> word_bounds(std::string_view s, uint32_t off) noexcept {
    if (s.empty()) return {0u, 0u};
    const uint32_t idx = clamp_utf8_boundary(s, std::min<uint32_t>(off, static_cast<uint32_t>(s.size() - 1u)));
    const bool want = is_word_byte(static_cast<unsigned char>(s[idx]));
    uint32_t a = idx;
    while (a > 0u) {
      const uint32_t p = step_grapheme_left(s, a);
      if (is_word_byte(static_cast<unsigned char>(s[p])) == want) a = p;
      else break;
    }
    uint32_t b = step_grapheme_right(s, idx);
    while (b < s.size() && is_word_byte(static_cast<unsigned char>(s[b])) == want) {
      b = step_grapheme_right(s, b);
    }
    return {a, b};
  }

  bool has_selection_ = false;
  bool dragging_ = false;
  bool handle_drag_ = false;
  bool touch_handles_ = false;
  uint8_t granularity_ = 0u;
  float handle_offset_x_ = 0.0f;
  float handle_offset_y_ = 0.0f;
  uint32_t click_count_ = 0u;
  uint64_t last_press_us_ = 0u;
  float last_x_ = 0.0f;
  float last_y_ = 0.0f;
  uint32_t last_node_id_ = 0u;
  uint32_t scope_id_ = 0u;
  uint32_t scene_epoch_ = 0u;
  CanvasSelectionEndpoint origin_start_{};
  CanvasSelectionEndpoint origin_end_{};
  CanvasSelectionEndpoint anchor_{};
  CanvasSelectionEndpoint focus_{};
};

}  // namespace nv::host
