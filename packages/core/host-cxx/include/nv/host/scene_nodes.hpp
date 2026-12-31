// NV host runtime: decoded per-node view of a runtime scene for retained-view hosts.
//
// `SceneTables` binds every core table a native view host renders (generated `NvTableDesc`s,
// no hand-written layouts). `read_node` decodes one node into `NodeData`: kind (from
// `NvNodeRow::primary_slot`), absolute and parent-relative rects, visual style, inherited
// typography (via `#[nv_table(inherited)]` word 0 `explicit_bit` checks), text,
// scroll, interaction, and accessibility fields. String views borrow the scene and
// are valid only while its `RuntimeSceneGuard` is held.
//
// Floats are sealed here, once, for every host: app-written NaN / Inf / negative extents become
// the field's neutral value (sizes 0, opacity 1, inherited typography, "no request" NaN for
// programmatic scroll and absent a11y values), so no native setter ever sees them and `NodeData`
// equality stays reflexive.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>

#include "../generated/nv_abi.generated.h"
#include "../generated/nv_mask_image.generated.hpp"
#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "accname.hpp"
#include "bound_table.hpp"
#include "box_borders.hpp"
#include "list_semantics.hpp"
#include "runtime_session.hpp"
#include "text_style.hpp"
#include "transform.hpp"

namespace nv::host {

/// Whether `raw` is a `BlendMode` (`NV_BLEND_MODE_*`).
[[nodiscard]] constexpr bool is_valid_blend_mode(uint32_t raw) noexcept {
  return raw <= NV_OVERRIDE_MIX_BLEND_MODE_MAX;
}

/// Realized view kind: the node's `primary_slot` table (`RealizationOrder`), else `View`.
/// Inline descendants inside a `Text` paragraph root have `NV_NODE_ROW_FLAG_INLINE` set and are
/// compiled into the parent's `NodeData::paragraph` instead of separate views.
enum class NodeKind : uint8_t { View, Text, Scroll };

/// Listener bit of one per-table event in its table's `EventSet` word (`1u << event_id`).
[[nodiscard]] constexpr uint32_t event_set_bit(NvInteractionEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NV_INTERACTION_EVENT_PASTE) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NvScrollEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NV_SCROLL_EVENT_PREPARE) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NvLayoutEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NV_LAYOUT_EVENT_VISIBILITY) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NvDragDropEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NV_DRAG_DROP_EVENT_DROP) ? (uint32_t{1} << id) : 0u;
}

/// `v` when finite, else `fallback`.
[[nodiscard]] inline float finite_or(float v, float fallback) noexcept { return std::isfinite(v) ? v : fallback; }
/// A size / thickness: finite and non-negative, else 0.
[[nodiscard]] inline float extent(float v) noexcept { return std::isfinite(v) && v > 0.0f ? v : 0.0f; }
[[nodiscard]] inline NvLayoutRect sealed_rect(NvLayoutRect r) noexcept {
  return NvLayoutRect{finite_or(r.x, 0.0f), finite_or(r.y, 0.0f), extent(r.width), extent(r.height)};
}

struct VisualStyle {
  uint32_t background = 0u;
  uint32_t border_color = 0u;
  float border_width = 0.0f;
  float border_radius = 0.0f;
  float opacity = 1.0f;
  int32_t z_index = 0;
  uint8_t overflow_x = NV_OVERFLOW_VISIBLE;
  uint8_t overflow_y = NV_OVERFLOW_VISIBLE;
  uint8_t visibility = NV_VISIBILITY_INHERIT;
  uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
  uint8_t corner_shape = NV_CORNER_SHAPE_KIND_ROUND;
  uint8_t border_style = NV_BORDER_STYLE_SOLID;
  uint8_t outline_style = NV_BORDER_STYLE_SOLID;
  uint8_t mix_blend_mode = NV_BLEND_MODE_NORMAL;
  uint8_t isolation = NV_ISOLATION_AUTO;
  bool corners_logical = false;
  uint32_t box_borders = 0u, box_shadows = 0u, background_fill = 0u, clip_path = 0u, border_shape = 0u;
  uint32_t outline_color = 0u;
  float outline_width = 0.0f, outline_offset = 0.0f;
  uint32_t filter = 0u, backdrop_filter = 0u, mask_image = 0u;
  uint8_t border_corner_join = NV_BORDER_CORNER_JOIN_FLAT_CLIP;
};

/// True when `ov` clips overflowing children (`Hidden`, `Scroll`, `Auto`, or `Clip`).
[[nodiscard]] constexpr bool clips_overflow(uint8_t ov) noexcept { return ov != NV_OVERFLOW_VISIBLE; }
/// True when `ov` enables user/programmatic scrolling (`Scroll` or `Auto`; never `Clip`).
[[nodiscard]] constexpr bool is_scrollable_overflow(uint8_t ov) noexcept {
  return ov == NV_OVERFLOW_SCROLL || ov == NV_OVERFLOW_AUTO;
}

struct ScrollData {
  uint32_t events = 0u;  // `NV_SCROLL_EVENT_SET_*` bits
  uint8_t axes = NV_SCROLL_AXES_VERTICAL, scrollbars = NV_SCROLLBARS_AUTO;
  uint8_t overscroll_behavior_x = NV_OVERSCROLL_BEHAVIOR_AUTO, overscroll_behavior_y = NV_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overflow_anchor = NV_OVERFLOW_ANCHOR_AUTO;
  bool paging = false, bounce = false;
  uint8_t keyboard_dismiss_mode = NV_KEYBOARD_DISMISS_MODE_NONE;
  float requested_x = NAN, requested_y = NAN;  // programmatic target, NaN = unchanged
  uint32_t requested_seq = 0u;
  float fading_edge_length = 0.0f;
  uint8_t scroll_snap_axis = NV_SCROLL_SNAP_AXIS_NONE, scroll_snap_strictness = NV_SCROLL_SNAP_STRICTNESS_PROXIMITY;
  float scroll_padding_top = 0.0f, scroll_padding_right = 0.0f, scroll_padding_bottom = 0.0f, scroll_padding_left = 0.0f;
};

/// Physical pointer hit-area outset past the border box in logical px (`Interaction::hit_outset_*`).
struct HitOutset {
  uint8_t top = 0u, right = 0u, bottom = 0u, left = 0u;
  [[nodiscard]] constexpr bool is_zero() const noexcept { return (top | right | bottom | left) == 0u; }
  [[nodiscard]] constexpr bool contains(float lx, float ly, float w, float h) const noexcept {
    return w >= 0.0f && h >= 0.0f && lx >= -static_cast<float>(left) && lx <= w + static_cast<float>(right) &&
           ly >= -static_cast<float>(top) && ly <= h + static_cast<float>(bottom);
  }
  bool operator==(const HitOutset&) const noexcept = default;
};

struct InteractionData {
  uint32_t events = 0u;  // `NV_INTERACTION_EVENT_SET_*` bits
  uint8_t cursor = 0u;
  bool disabled = false, focusable = false;
  std::optional<int16_t> tab_index;
  bool captures_text_keys = false, keep_focus_on_press = false, inert = false;
  HitOutset hit_outset{};
};

struct DragDropData {
  uint32_t events = 0u;  // `NV_DRAG_DROP_EVENT_SET_*` bits
  bool draggable = false;
  uint8_t accept = 0u;       // `NV_DRAG_ACCEPT_MASK_*` bits
  uint8_t drop_effect = 0u;  // `NV_DROP_EFFECT_*`
  std::string_view drag_mime;
  std::string_view drag_data;
};

struct AccessibilityData {
  bool present = false;
  std::optional<uint8_t> role;  // `NV_ARIA_ROLE_*` when set
  uint8_t level = 0u;
  bool hidden = false;
  std::optional<uint8_t> checked, selected, expanded, pressed;  // `NV_ARIA_TRI_STATE_*` when set
  std::string_view label, hint, value_text;
  float value_now = NAN, value_min = NAN, value_max = NAN;
  bool modal = false;
  std::optional<uint8_t> live, orientation, autocomplete, has_popup, current;
  bool invalid = false, multiselectable = false, busy = false, multiline = false, read_only = false, required = false, until_found = false;
  std::string_view key_shortcuts;
  uint32_t relations = 0u;  // `ResourceId` (`nv.res.aria_relations`), 0 = none
  uint32_t pos_in_set = 0u, set_size = 0u, list_item_count = 0u;
};

struct DebugIdData {
  std::string_view test_id;
  std::string_view id;
  std::string_view slot_name;
};

/// Identity and geometry of one live node: all a geometry-only `move` needs.
struct NodeGeometry {
  uint32_t id = 0u;  // packed `NodeId`
  uint32_t index = 0u;
  /// Packed `NodeId` of the nearest box-generating ancestor: the scene parent, skipping
  /// `display: contents` ancestors (which get no native view). 0 for the root.
  uint32_t parent = 0u;
  NodeKind kind = NodeKind::View;
  NvLayoutRect rect{};   // absolute (not scroll-shifted)
  NvLayoutRect local{};  // relative to `parent`'s rect
  /// Content box (inside border and padding) relative to `rect`'s origin: where a host draws
  /// text, inputs, and component leaves (layout rects are border boxes).
  NvLayoutRect content{};
  /// Sealed `nv.transform` (identity without a row); `transform.matrix(rect.width, rect.height)`
  /// is the paint matrix in the view's own coordinates.
  Transform2D transform{};
};

/// Everything a view shows for one live node.
struct NodeData : NodeGeometry {
  std::span<const uint32_t> children;  // packed `NodeId`s
  uint32_t layout_events = 0u;         // `NV_LAYOUT_EVENT_SET_*` bits
  VisualStyle visual;
  TextStyle text_style;
  /// Painted text: a paragraph's `text-overflow` truncated text while a cut is applied.
  std::string_view text;
  /// Logical (never truncated) text, which accessibility reads; equals `text` without a cut.
  std::string_view full_text;
  std::optional<NvTextParagraphView> paragraph;
  ScrollData scroll;
  InteractionData interaction;
  DragDropData drag_drop;
  AccessibilityData a11y;
  DebugIdData debug_id;
  /// `true` when `nv.text` is attached.
  bool has_text = false;
  /// `true` when `nv.scroll` is attached (priority-0 container modifier).
  bool has_scroll = false;
  /// `is_display_none`: effectively `display: none` under the runtime's cascade.
  bool display_none = false;
  /// CSS-inherited `visibility: hidden` (honoring `visibility: visible` overrides).
  bool visibility_hidden = false;
  /// CSS-inherited `pointer-events: none` (honoring `pointer-events: auto` overrides).
  bool pointer_events_none = false;
  /// CSS-inherited `direction: rtl` (`Layout::direction`).
  bool is_rtl = false;

  [[nodiscard]] bool is_root() const noexcept { return index == kRootIndex; }
  [[nodiscard]] bool hidden() const noexcept {
    return display_none || visual.visibility == NV_VISIBILITY_HIDDEN || visual.opacity <= 0.001f;
  }
  [[nodiscard]] bool wants(NvInteractionEvent ev) const noexcept {
    return !interaction.disabled && (interaction.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NvScrollEvent ev) const noexcept {
    return !interaction.disabled && (scroll.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NvLayoutEvent ev) const noexcept {
    return !interaction.disabled && (layout_events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NvDragDropEvent ev) const noexcept {
    return !interaction.disabled && (drag_drop.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool scrollable() const noexcept {
    return has_scroll || kind == NodeKind::Scroll || is_scrollable_overflow(visual.overflow_x) ||
           is_scrollable_overflow(visual.overflow_y);
  }
};

/// WAI-ARIA 1.2 §5.2.8.1 presentational role conflict: focusable or global ARIA overrides `role="presentation"`.
[[nodiscard]] inline bool presentational_role_conflict(const NodeData& node) noexcept {
  const auto& i = node.interaction;
  const bool focusable = !i.disabled && (i.focusable || i.tab_index.has_value() || i.captures_text_keys ||
      (i.events & (event_set_bit(NV_INTERACTION_EVENT_FOCUS) | event_set_bit(NV_INTERACTION_EVENT_BLUR))) != 0u);
  const auto& a = node.a11y;
  const bool global_aria = a.present && (!a.label.empty() || !a.hint.empty() || !a.key_shortcuts.empty() ||
      a.live.has_value() || a.current.has_value() || a.invalid || a.busy || a.has_popup.has_value() || a.relations != 0u);
  return focusable || global_aria;
}

/// True when `role="presentation"` applies without a WAI-ARIA focusable/global-ARIA conflict.
[[nodiscard]] inline bool is_effective_presentation(const NodeData& node) noexcept {
  return node.a11y.present && node.a11y.role == static_cast<uint8_t>(NV_ARIA_ROLE_PRESENTATION) &&
         !presentational_role_conflict(node);
}

/// `NV_ARIA_ROLE_*` of `node`: its explicit `nv.accessibility.role` (honoring presentation conflict
/// resolution), else canonical precedence (`Scroll > TextContent > Press(Button) > None`).
[[nodiscard]] inline std::optional<uint8_t> aria_role(const NodeData& node) noexcept {
  if (node.a11y.present && node.a11y.role.has_value() &&
      (*node.a11y.role != static_cast<uint8_t>(NV_ARIA_ROLE_PRESENTATION) || !presentational_role_conflict(node))) {
    return node.a11y.role;
  }
  if (node.has_scroll || node.kind == NodeKind::Scroll) return static_cast<uint8_t>(NV_ARIA_ROLE_SCROLL_AREA);
  if (node.has_text || node.kind == NodeKind::Text) return static_cast<uint8_t>(NV_ARIA_ROLE_TEXT);
  return node.wants(NV_INTERACTION_EVENT_PRESS) ? std::optional<uint8_t>(static_cast<uint8_t>(NV_ARIA_ROLE_BUTTON)) : std::nullopt;
}

/// Raw accessible name of `node` (even if hidden — used for `aria-labelledby`/`aria-describedby` targets).
[[nodiscard]] inline std::string_view raw_accessible_label(const NodeData& node) noexcept {
  if (!node.a11y.label.empty()) return node.a11y.label;
  if (node.kind == NodeKind::Text || node.paragraph.has_value()) return node.full_text;
  return {};
}

/// Accessible name of `node`: skips hidden (`display: none`, `aria-hidden`, `visibility: hidden`,
/// `inert`, `until-found`) and non-conflicting decorative (`role="presentation"`) nodes.
[[nodiscard]] inline std::string_view accessible_label(const NodeData& node) noexcept {
  if (node.display_none || node.visibility_hidden || node.a11y.hidden || node.a11y.until_found ||
      node.interaction.inert || is_effective_presentation(node)) return {};
  return raw_accessible_label(node);
}

/// Registry of `table_flags::STACKING_CONTEXT` keys (`nv.glass` default) bound once per scene.
struct StackingContextTableRegistry {
  static constexpr size_t kMaxKeys = 16u;
  Key64 keys[kMaxKeys] = {Key64::of("nv.glass")};
  size_t count = 1u;
  static StackingContextTableRegistry& instance() noexcept { static StackingContextTableRegistry r; return r; }
  void add(Key64 key) noexcept {
    for (size_t i = 0u; i < count; ++i) if (keys[i] == key) return;
    if (count < kMaxKeys) keys[count++] = key;
  }
};
inline void register_stacking_context_table(Key64 key) noexcept { StackingContextTableRegistry::instance().add(key); }
inline void register_stacking_context_table(const NvTableDesc& desc) noexcept {
  if ((desc.flags & uint16_t{1u << 5u}) != 0u) StackingContextTableRegistry::instance().add(Key64{desc.key});
}

/// Every core table a retained-view host renders, bound to one scene.
struct SceneTables {
  BoundTable layout, visual, typography, text, scroll, accessibility, interaction, drag_drop, debug_id, overlay, transform;
  std::optional<TableReader> set_semantics;
  uint32_t stacking_context_slots[4]{};
  void bind(const SceneReader& scene) {
    set_semantics = scene.find_table(kSetSemanticsTableKey);
    layout.bind(scene, NV_TABLE_LAYOUT_DESC); visual.bind(scene, NV_TABLE_VISUAL_DESC);
    typography.bind(scene, NV_TABLE_TYPOGRAPHY_DESC); text.bind(scene, NV_TABLE_TEXT_DESC);
    scroll.bind(scene, NV_TABLE_SCROLL_DESC); accessibility.bind(scene, NV_TABLE_ACCESSIBILITY_DESC);
    interaction.bind(scene, NV_TABLE_INTERACTION_DESC); drag_drop.bind(scene, NV_TABLE_DRAG_DROP_DESC);
    debug_id.bind(scene, NV_TABLE_DEBUG_ID_DESC); overlay.bind(scene, NV_TABLE_OVERLAY_DESC);
    transform.bind(scene, NV_TABLE_TRANSFORM_DESC);
    stacking_context_slots[0] = stacking_context_slots[1] = stacking_context_slots[2] = stacking_context_slots[3] = 0u;
    const auto& reg = StackingContextTableRegistry::instance();
    for (size_t i = 0u; i < reg.count; ++i) {
      if (const auto t = scene.find_table(reg.keys[i]); t.has_value()) mark_stacking_context_slot(static_cast<uint8_t>(t->slot()));
    }
  }
  void mark_stacking_context_slot(uint8_t slot) noexcept {
    if (slot < 128u) stacking_context_slots[slot >> 5u] |= (uint32_t{1} << (slot & 31u));
  }
  [[nodiscard]] bool has_stacking_context_table(const NvNodeRow& row) const noexcept {
    return ((row.table_set[0] & stacking_context_slots[0]) | (row.table_set[1] & stacking_context_slots[1]) |
            (row.table_set[2] & stacking_context_slots[2]) | (row.table_set[3] & stacking_context_slots[3])) != 0u;
  }
  [[nodiscard]] NodeKind kind_of(const NvNodeRow& row, uint32_t index) const noexcept {
    const auto is = [p = row.primary_slot](const BoundTable& t) { return t.slot() == std::optional<uint32_t>(p); };
    if (is(text)) return NodeKind::Text;
    if (row.primary_slot == NV_PRIMARY_SLOT_NONE && scroll.row_of(index, row)) return NodeKind::Scroll;
    return NodeKind::View;
  }
};

/// `parent` with node `index`'s explicit `nv.typography` applied.
[[nodiscard]] inline TextStyle inherit_text_style(const TextStyle& parent, const SceneTables& t,
                                                  const SceneReader& scene, uint32_t index) noexcept {
  return inherit_text_style(parent, t.typography, scene, index);
}

/// Zero-allocation bottom-up resolution of all inherited `nv.typography` fields for node `idx`.
[[nodiscard]] inline TextStyle resolve_inherited_text_style(const SceneReader& scene, const SceneTables& t,
                                                            uint32_t idx) noexcept {
  return resolve_inherited_text_style(scene, t.typography, idx);
}

/// What `decide(index, row)` says about node `index` or, as long as it has no answer, about the nodes around it, from the
/// inside out.
template <class Decide>
[[nodiscard]] inline auto nearest_answer(const SceneReader& s, uint32_t index, Decide&& decide) noexcept
    -> decltype(decide(index, *s.row(index))) {
  for (uint32_t hops = 0u, cap = s.node_capacity(); hops < cap && s.is_live(index); ++hops) {
    const NvNodeRow* row = s.row(index);
    if (row == nullptr) break;
    if (auto answer = decide(index, *row)) return answer;
    if (row->parent == 0u || node_index(row->parent) == index) break;
    index = node_index(row->parent);
  }
  return std::nullopt;
}

/// What an inherited field says: `yes`, `no`, or nothing.
[[nodiscard]] constexpr std::optional<bool> either(uint32_t value, uint32_t yes, uint32_t no) noexcept {
  return value == yes ? std::optional<bool>(true) : value == no ? std::optional<bool>(false) : std::nullopt;
}

/// CSS-inherited `direction: rtl` for `index`: walks ancestors while `NV_DIRECTION_INHERIT`.
[[nodiscard]] inline bool effective_is_rtl(const SceneReader& scene, const BoundTable& layout, uint32_t index) noexcept {
  return nearest_answer(scene, index, [&](uint32_t i, const NvNodeRow& row) {
    return either(layout.at(i, row).bits(NV_TABLE_LAYOUT_DIRECTION), NV_DIRECTION_RTL, NV_DIRECTION_LTR);
  }).value_or(false);
}

/// Node `index` is effectively `display: none` (`box_kinds` fact `NONE`) under the runtime's
/// cascade (`show_on`, `@media`, `@container`, state rules, a closed `nv.overlay`); its hidden
/// native view hides its subtree.
[[nodiscard]] inline bool is_display_none(const SceneReader& scene, uint32_t index) noexcept {
  return scene.box_kind(index) == NV_BOX_KIND_NONE;
}

/// Whether node `index` or something around it is `display: none`.
[[nodiscard]] inline bool is_subtree_display_none(const SceneReader& scene, uint32_t index) noexcept {
  return nearest_answer(scene, index, [&](uint32_t i, const NvNodeRow&) {
    return is_display_none(scene, i) ? std::optional<bool>(true) : std::nullopt;
  }).value_or(false);
}

/// CSS-inherited `visibility: hidden` (honoring explicit `visibility: visible` descendant overrides).
[[nodiscard]] inline bool effective_visibility_hidden(const SceneReader& s, const BoundTable& vis, uint32_t index) noexcept {
  return nearest_answer(s, index, [&](uint32_t i, const NvNodeRow& row) {
    const RowRef r = vis.at(i, row);
    return r.present() ? either(r.bits(NV_TABLE_VISUAL_VISIBILITY), NV_VISIBILITY_HIDDEN, NV_VISIBILITY_VISIBLE) : std::nullopt;
  }).value_or(false);
}

/// CSS-inherited `pointer-events: none` (honoring explicit `pointer-events: auto` descendant overrides).
[[nodiscard]] inline bool effective_pointer_events_none(const SceneReader& s, const BoundTable& inter, uint32_t index) noexcept {
  return nearest_answer(s, index, [&](uint32_t i, const NvNodeRow& row) -> std::optional<bool> {
    const RowRef r = inter.at(i, row);
    const auto events = r.present() ? r.opt_bits(NV_TABLE_INTERACTION_POINTER_EVENTS) : std::nullopt;
    return events ? std::optional<bool>(*events == NV_POINTER_EVENTS_NONE) : std::nullopt;
  }).value_or(false);
}

/// True when `index` or any live ancestor carries `Interaction::disabled == true`.
[[nodiscard]] inline bool is_subtree_disabled(const SceneReader& scene, const BoundTable& interaction,
                                              uint32_t index) noexcept {
  return nearest_answer(scene, index, [&](uint32_t i, const NvNodeRow& row) {
    const RowRef r = interaction.at(i, row);
    return r.present() && r.boolean(NV_TABLE_INTERACTION_DISABLED) ? std::optional<bool>(true) : std::nullopt;
  }).value_or(false);
}

/// Convenience overload binding only `NV_TABLE_INTERACTION_DESC` on the stack.
[[nodiscard]] inline bool is_subtree_disabled(const SceneReader& scene, uint32_t index) noexcept {
  BoundTable interaction;
  interaction.bind(scene, NV_TABLE_INTERACTION_DESC);
  return is_subtree_disabled(scene, interaction, index);
}

/// Non-root node `index` is effectively `display: contents` (`box_kinds` fact `CONTENTS`): it
/// generates no box and gets no native view; its children are laid out, painted, hit-tested and
/// attached as children of its nearest box-generating ancestor. The root always generates the
/// viewport box.
[[nodiscard]] inline bool is_display_contents(const SceneReader& scene, uint32_t index) noexcept {
  return index != kRootIndex && scene.box_kind(index) == NV_BOX_KIND_CONTENTS;
}

/// Packed `NodeId` of the nearest box-generating ancestor of live node `index` whose row is
/// `row` (`NodeGeometry::parent`), 0 for the root.
[[nodiscard]] inline uint32_t box_parent(const SceneReader& scene, uint32_t index, const NvNodeRow& row) noexcept {
  if (index == kRootIndex) return 0u;
  uint32_t parent = row.parent;
  // Bounded: a malformed parent cycle cannot spin.
  for (uint32_t hops = 0u; parent != 0u && hops < scene.node_capacity(); ++hops) {
    const uint32_t p = node_index(parent);
    const NvNodeRow* prow = (is_display_contents(scene, p) || scene.is_inline(p)) ? scene.row(p) : nullptr;
    if (prow == nullptr) return parent;
    parent = prow->parent;
  }
  return parent;
}

namespace detail {
/// Fills `g` from `row` of node `index` (`kind` before the text-wrapper rule).
inline void read_geometry_row(const SceneReader& scene, const SceneTables& t, uint32_t index,
                              const NvNodeRow& row, const RowRef& l, const RowRef& v, NodeGeometry& g) noexcept {
  g.index = index;
  g.id = make_node_id(index, row.generation);
  g.kind = t.kind_of(row, index);
  g.transform = Transform2D::read(t.transform.at(index, row));
  const NvOverlayItem* ov =
      scene.top_layer_state(g.id) == NV_TOP_LAYER_STATE_HOISTED ? scene.top_layer().find(g.id) : nullptr;
  const NvLayoutRect* parent_rect = nullptr;
  if (ov != nullptr) {
    g.parent = 0u;
    g.rect = sealed_rect(NvLayoutRect{ov->x, ov->y, ov->width, ov->height});
    g.local = g.rect;
    parent_rect = scene.rect(kRootIndex);
  } else {
    g.parent = box_parent(scene, index, row);
    g.rect = sealed_rect(*scene.rect(index));
    g.local = g.rect;
    parent_rect = g.parent != 0u ? scene.rect(node_index(g.parent)) : nullptr;
    if (parent_rect != nullptr) {
      const NvLayoutRect parent = sealed_rect(*parent_rect);
      g.local.x = finite_or(g.local.x - parent.x, 0.0f);  // FLT_MAX - -FLT_MAX overflows
      g.local.y = finite_or(g.local.y - parent.y, 0.0f);
    }
  }
  // Content box: border (`nv.visual.border_width`, all sides) + padding. Percent padding resolves
  // against the containing block's width on every side, as in CSS and the runtime's layout.
  const float basis = parent_rect != nullptr ? sealed_rect(*parent_rect).width : g.rect.width;  // root: viewport
  const auto pad = [&](NvFieldSpec f) {
    const LengthValue len = l.length(f);
    return extent(len.unit == NV_LENGTH_POINTS ? len.value : len.unit == NV_LENGTH_PERCENT ? basis * len.value / 100.0f : 0.0f);
  };
  const uint32_t bb_res = v.bits(NV_TABLE_VISUAL_BOX_BORDERS);
  const auto bb_bytes = bb_res != 0u ? scene.resource_bytes(bb_res, kBoxBordersKind) : std::span<const uint8_t>{};
  const auto bw = resolve_border_widths(v.f32(NV_TABLE_VISUAL_BORDER_WIDTH),
                                        static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_BORDER_STYLE)),
                                        bb_bytes, effective_is_rtl(scene, t.layout, index));
  const float left = bw[3] + pad(NV_TABLE_LAYOUT_PADDING_LEFT);
  const float top = bw[0] + pad(NV_TABLE_LAYOUT_PADDING_TOP);
  const float right = bw[1] + pad(NV_TABLE_LAYOUT_PADDING_RIGHT);
  const float bottom = bw[2] + pad(NV_TABLE_LAYOUT_PADDING_BOTTOM);
  g.content = NvLayoutRect{left, top, std::max(0.0f, g.rect.width - left - right),
                            std::max(0.0f, g.rect.height - top - bottom)};
}

[[nodiscard]] inline std::optional<uint8_t> opt_u8(const RowRef& r, FieldSpec f) noexcept {
  const std::optional<uint32_t> v = r.opt_bits(f);
  return v ? std::optional<uint8_t>(static_cast<uint8_t>(*v)) : std::nullopt;
}

[[nodiscard]] inline float opt_finite_or_nan(const RowRef& r, FieldSpec f) noexcept {
  const std::optional<float> v = r.opt_f32(f);
  return v ? finite_or(*v, NAN) : NAN;
}
}  // namespace detail

/// Identity and geometry of live node `index` (`std::nullopt` when it has no row).
[[nodiscard]] inline std::optional<NodeGeometry> read_geometry(const SceneReader& scene, const SceneTables& t,
                                                               uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr) return std::nullopt;
  NodeGeometry g;
  detail::read_geometry_row(scene, t, index, *row, t.layout.at(index, *row), t.visual.at(index, *row), g);
  return g;
}

/// Decodes only the 5 chrome tables (`Layout`, `Visual`, `Interaction`, `Accessibility`,
/// `DragDrop`, plus `link` presence bit) for component-managed nodes, skipping text/input/scroll.
[[nodiscard]] inline NodeData read_node_chrome(const SceneReader& scene, const SceneTables& t, uint32_t index) noexcept {
  NodeData n;
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr) return n;
  const RowRef l = t.layout.at(index, *row);
  const RowRef v = t.visual.at(index, *row);
  detail::read_geometry_row(scene, t, index, *row, l, v, n);
  n.kind = NodeKind::View;
  n.children = scene.node_children(index).value_or(std::span<const uint32_t>());
  n.layout_events = l.events(NV_TABLE_LAYOUT_EVENTS_WORD);
  n.display_none = is_display_none(scene, index);
  n.visibility_hidden = effective_visibility_hidden(scene, t.visual, index);
  n.pointer_events_none = effective_pointer_events_none(scene, t.interaction, index);
  n.is_rtl = effective_is_rtl(scene, t.layout, index);
  n.visual = VisualStyle{v.bits(NV_TABLE_VISUAL_BACKGROUND), v.bits(NV_TABLE_VISUAL_BORDER_COLOR),
                         extent(v.f32(NV_TABLE_VISUAL_BORDER_WIDTH)), extent(v.f32(NV_TABLE_VISUAL_BORDER_RADIUS)),
                         std::clamp(finite_or(v.f32(NV_TABLE_VISUAL_OPACITY), 1.0f), 0.0f, 1.0f),
                         v.i32(NV_TABLE_VISUAL_Z_INDEX), static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_OVERFLOW_X)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_OVERFLOW_Y)),
                         n.display_none ? static_cast<uint8_t>(NV_VISIBILITY_HIDDEN)
                                        : static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_VISIBILITY)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_CORNER_CURVE)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_CORNER_SHAPE)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_BORDER_STYLE)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_OUTLINE_STYLE)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_MIX_BLEND_MODE)),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_ISOLATION)),
                         v.boolean(NV_TABLE_VISUAL_CORNERS_LOGICAL), v.bits(NV_TABLE_VISUAL_BOX_BORDERS),
                         v.bits(NV_TABLE_VISUAL_BOX_SHADOWS), v.bits(NV_TABLE_VISUAL_BACKGROUND_FILL),
                         v.bits(NV_TABLE_VISUAL_CLIP_PATH), v.bits(NV_TABLE_VISUAL_BORDER_SHAPE),
                         v.bits(NV_TABLE_VISUAL_OUTLINE_COLOR), extent(v.f32(NV_TABLE_VISUAL_OUTLINE_WIDTH)),
                         finite_or(v.f32(NV_TABLE_VISUAL_OUTLINE_OFFSET), 0.0f), v.bits(NV_TABLE_VISUAL_FILTER),
                         v.bits(NV_TABLE_VISUAL_BACKDROP_FILTER), v.bits(NV_TABLE_VISUAL_MASK_IMAGE),
                         static_cast<uint8_t>(v.bits(NV_TABLE_VISUAL_BORDER_CORNER_JOIN))};
  if (const RowRef r = t.interaction.at(index, *row); r.present()) {
    const std::optional<int32_t> tab = r.opt_i32(NV_TABLE_INTERACTION_TAB_INDEX);
    n.interaction = InteractionData{
        r.events(NV_TABLE_INTERACTION_EVENTS_WORD), static_cast<uint8_t>(r.bits(NV_TABLE_INTERACTION_CURSOR)),
        r.boolean(NV_TABLE_INTERACTION_DISABLED), r.boolean(NV_TABLE_INTERACTION_FOCUSABLE),
        tab ? std::optional<int16_t>(static_cast<int16_t>(*tab)) : std::nullopt,
        r.boolean(NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS), r.boolean(NV_TABLE_INTERACTION_KEEP_FOCUS_ON_PRESS),
        r.boolean(NV_TABLE_INTERACTION_INERT),
        HitOutset{static_cast<uint8_t>(r.bits(NV_TABLE_INTERACTION_HIT_OUTSET_TOP)),
                  static_cast<uint8_t>(r.bits(NV_TABLE_INTERACTION_HIT_OUTSET_RIGHT)),
                  static_cast<uint8_t>(r.bits(NV_TABLE_INTERACTION_HIT_OUTSET_BOTTOM)),
                  static_cast<uint8_t>(r.bits(NV_TABLE_INTERACTION_HIT_OUTSET_LEFT))}};
  }
  if (const RowRef r = t.drag_drop.at(index, *row); r.present()) {
    n.drag_drop = DragDropData{r.events(NV_TABLE_DRAG_DROP_EVENTS_WORD), r.boolean(NV_TABLE_DRAG_DROP_DRAGGABLE),
                               static_cast<uint8_t>(r.bits(NV_TABLE_DRAG_DROP_ACCEPT)),
                               static_cast<uint8_t>(r.bits(NV_TABLE_DRAG_DROP_DROP_EFFECT)),
                               r.str(NV_TABLE_DRAG_DROP_DRAG_MIME, scene), r.str(NV_TABLE_DRAG_DROP_DRAG_DATA, scene)};
  }
  if (const RowRef r = t.accessibility.at(index, *row); r.present()) {
    n.a11y = AccessibilityData{true, detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_ROLE),
                               static_cast<uint8_t>(r.opt_u32(NV_TABLE_ACCESSIBILITY_LEVEL).value_or(0u)),
                               r.boolean(NV_TABLE_ACCESSIBILITY_HIDDEN),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_CHECKED),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_SELECTED),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_EXPANDED),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_PRESSED),
                               r.str(NV_TABLE_ACCESSIBILITY_LABEL, scene), r.str(NV_TABLE_ACCESSIBILITY_HINT, scene),
                               r.str(NV_TABLE_ACCESSIBILITY_VALUE_TEXT, scene),
                               detail::opt_finite_or_nan(r, NV_TABLE_ACCESSIBILITY_VALUE_NOW),
                               detail::opt_finite_or_nan(r, NV_TABLE_ACCESSIBILITY_VALUE_MIN),
                               detail::opt_finite_or_nan(r, NV_TABLE_ACCESSIBILITY_VALUE_MAX),
                               r.boolean(NV_TABLE_ACCESSIBILITY_MODAL), detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_LIVE),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_ORIENTATION),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_AUTOCOMPLETE),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_HAS_POPUP),
                               detail::opt_u8(r, NV_TABLE_ACCESSIBILITY_CURRENT),
                               r.boolean(NV_TABLE_ACCESSIBILITY_INVALID), r.boolean(NV_TABLE_ACCESSIBILITY_MULTISELECTABLE),
                               r.boolean(NV_TABLE_ACCESSIBILITY_BUSY), r.boolean(NV_TABLE_ACCESSIBILITY_MULTILINE),
                               r.boolean(NV_TABLE_ACCESSIBILITY_READ_ONLY), r.boolean(NV_TABLE_ACCESSIBILITY_REQUIRED),
                               r.boolean(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND),
                               r.str(NV_TABLE_ACCESSIBILITY_KEY_SHORTCUTS, scene), r.bits(NV_TABLE_ACCESSIBILITY_RELATIONS)};
    const ListSetPosition at = set_position(scene, t.accessibility, t.set_semantics, index, n.a11y.role);
    n.a11y.pos_in_set = at.pos_in_set; n.a11y.set_size = at.set_size;
    if (n.a11y.role == static_cast<uint8_t>(NV_ARIA_ROLE_LIST)) {
      n.a11y.list_item_count = list_item_count(scene, t.accessibility, index);
    }
  }
  return n;
}

/// Decodes live node `index` (a default `NodeData` when it has no row). `text_style` is its
/// resolved (inherited) style.
[[nodiscard]] inline NodeData read_node(const SceneReader& scene, const SceneTables& t, uint32_t index,
                                        const TextStyle& text_style) noexcept {
  NodeData n = read_node_chrome(scene, t, index);
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr) return n;
  n.kind = t.kind_of(*row, index);
  n.children = scene.node_children(index).value_or(std::span<const uint32_t>());
  n.paragraph = scene.paragraph_view(index);
  const RowRef tr = t.text.at(index, *row);
  n.has_text = tr.present();
  n.text = n.paragraph ? str_view(n.paragraph->text) : tr.str(NV_TABLE_TEXT_TEXT, scene);
  const NvParagraphSpan* span = n.paragraph ? scene.paragraph_of(index) : nullptr;
  n.full_text = span != nullptr ? scene.paragraph_full_text_of(*span) : n.text;
  n.text_style = text_style;

  if (const RowRef r = t.scroll.at(index, *row); r.present()) {
    n.has_scroll = true;
    n.scroll = ScrollData{r.events(NV_TABLE_SCROLL_EVENTS_WORD), static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_AXES)),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_SCROLLBARS)),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_OVERSCROLL_BEHAVIOR_X)),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_OVERSCROLL_BEHAVIOR_Y)),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_OVERFLOW_ANCHOR)),
                          r.boolean(NV_TABLE_SCROLL_PAGING), r.boolean(NV_TABLE_SCROLL_BOUNCE),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_KEYBOARD_DISMISS_MODE)),
                          detail::opt_finite_or_nan(r, NV_TABLE_SCROLL_REQUESTED_SCROLL_X),
                          detail::opt_finite_or_nan(r, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y),
                          r.bits(NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ), extent(r.f32(NV_TABLE_SCROLL_FADING_EDGE_LENGTH)),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_SCROLL_SNAP_AXIS)),
                          static_cast<uint8_t>(r.bits(NV_TABLE_SCROLL_SCROLL_SNAP_STRICTNESS)),
                          static_cast<float>(r.bits(NV_TABLE_SCROLL_SCROLL_PADDING_TOP)),
                          static_cast<float>(r.bits(NV_TABLE_SCROLL_SCROLL_PADDING_RIGHT)),
                          static_cast<float>(r.bits(NV_TABLE_SCROLL_SCROLL_PADDING_BOTTOM)),
                          static_cast<float>(r.bits(NV_TABLE_SCROLL_SCROLL_PADDING_LEFT))};
  }
  if (const RowRef r = t.debug_id.at(index, *row); r.present()) {
    n.debug_id = DebugIdData{r.str(NV_TABLE_DEBUG_ID_TEST_ID, scene), r.str(NV_TABLE_DEBUG_ID_ID, scene),
                             r.str(NV_TABLE_DEBUG_ID_SLOT, scene)};
  }
  return n;
}

/// Zero-allocation lookup of the nearest inherited `nv.typography.color` along `idx`'s ancestors.
[[nodiscard]] inline uint32_t resolve_inherited_text_color(const SceneReader& scene, const SceneTables& t, uint32_t idx) noexcept {
  return resolve_inherited_text_color(scene, t.typography, idx);
}
}  // namespace nv::host
