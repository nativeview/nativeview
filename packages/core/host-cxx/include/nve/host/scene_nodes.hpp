// NVE host runtime: decoded per-node view of a runtime scene for retained-view hosts.
//
// `SceneTables` binds every core table a native view host renders (generated `NveTableDesc`s,
// no hand-written layouts). `read_node` decodes one node into `NodeData`: kind (from
// `NveNodeRow::primary_slot`), absolute and parent-relative rects, visual style, inherited
// typography (via `#[nve_table(inherited)]` word 0 `explicit_bit` checks), text, image, text
// input, scroll, interaction, accessibility, and link fields. String views borrow the scene and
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
#include <string_view>

#include "../generated/nve_abi.generated.h"
#include "../generated/nve_tables.generated.h"
#include "bound_table.hpp"
#include "runtime_session.hpp"

namespace nve::host {

/// Realized view kind: the node's `primary_slot` table (`RealizationOrder`), else `View`.
/// Inline descendants inside a `Text` paragraph root have `NVE_NODE_ROW_FLAG_INLINE` set and are
/// compiled into the parent's `NodeData::paragraph` instead of separate views.
enum class NodeKind : uint8_t { View, Text, Image, TextInput, Scroll, Link };

/// Listener bit of one per-table event in its table's `EventSet` word (`1u << event_id`).
[[nodiscard]] constexpr uint32_t event_set_bit(NveInteractionEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NVE_INTERACTION_EVENT_POINTER_CANCEL) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NveTextInputEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NVE_TEXT_INPUT_EVENT_COMPOSITION_END) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NveScrollEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NVE_SCROLL_EVENT_SCROLL) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NveLayoutEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NVE_LAYOUT_EVENT_LAYOUT) ? (uint32_t{1} << id) : 0u;
}
[[nodiscard]] constexpr uint32_t event_set_bit(NveDragDropEvent ev) noexcept {
  const auto id = static_cast<uint32_t>(ev);
  return id <= static_cast<uint32_t>(NVE_DRAG_DROP_EVENT_DROP) ? (uint32_t{1} << id) : 0u;
}

/// `v` when finite, else `fallback`.
[[nodiscard]] inline float finite_or(float v, float fallback) noexcept { return std::isfinite(v) ? v : fallback; }
/// A size / thickness: finite and non-negative, else 0.
[[nodiscard]] inline float extent(float v) noexcept { return std::isfinite(v) && v > 0.0f ? v : 0.0f; }
[[nodiscard]] inline NveLayoutRect sealed_rect(NveLayoutRect r) noexcept {
  return NveLayoutRect{finite_or(r.x, 0.0f), finite_or(r.y, 0.0f), extent(r.width), extent(r.height)};
}

/// How a line breaker wraps text at the available width, from CSS `white-space`, `word-break`
/// and `overflow-wrap` (matching CSS Text 3 and the runtime measurer's contract).
enum class TextWrap : uint8_t {
  None,       // `white-space: nowrap | pre`: lines break only at `\n`
  Word,       // at word boundaries; an over-long word overflows (min-content = longest word)
  BreakWord,  // `overflow-wrap: break-word`: emergency break on overflow (min-content = longest word)
  Anywhere,   // `overflow-wrap: anywhere` / `word-break: break-word`: emergency break (min-content = 1 cluster)
  BreakAll,   // `word-break: break-all`: between any two characters (paint & min-content)
};

[[nodiscard]] constexpr TextWrap text_wrap(uint32_t white_space, uint32_t word_break, uint32_t overflow_wrap) noexcept {
  if (white_space == NVE_WHITE_SPACE_NO_WRAP || white_space == NVE_WHITE_SPACE_PRE) return TextWrap::None;
  if (word_break == NVE_WORD_BREAK_BREAK_ALL) return TextWrap::BreakAll;
  if (word_break == NVE_WORD_BREAK_BREAK_WORD || overflow_wrap == NVE_OVERFLOW_WRAP_ANYWHERE) {
    return TextWrap::Anywhere;
  }
  if (overflow_wrap == NVE_OVERFLOW_WRAP_BREAK_WORD) return TextWrap::BreakWord;
  return TextWrap::Word;
}

/// Effective wrap mode for a `max_width == 0` min-content probe (CSS Text 3 §5.5): soft wrap
/// opportunities from `overflow-wrap: break-word` do not shrink min-content (longest word, like
/// `Word`), whereas `Anywhere` and `BreakAll` allow breaking within words.
[[nodiscard]] constexpr TextWrap min_content_wrap(TextWrap wrap) noexcept {
  return wrap == TextWrap::BreakWord ? TextWrap::Word : wrap;
}

/// Fully resolved (inherited) text style.
struct TextStyle {
  uint32_t color = 0xFF000000u;
  float font_size = 16.0f;
  LengthValue line_height{NVE_LENGTH_AUTO, 0.0f};
  float letter_spacing = 0.0f;
  std::string_view font_family;
  uint32_t max_lines = 0u;
  uint16_t font_weight = 400u;
  uint8_t font_style = NVE_FONT_STYLE_NORMAL;
  uint8_t white_space = NVE_WHITE_SPACE_NORMAL;
  uint8_t word_break = NVE_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NVE_OVERFLOW_WRAP_NORMAL;
  uint8_t text_align = NVE_TEXT_ALIGN_START;
  uint8_t text_decoration = 0u;
  uint8_t vertical_align = NVE_VERTICAL_ALIGN_BASELINE;
  uint8_t user_select = NVE_USER_SELECT_AUTO;

  [[nodiscard]] constexpr TextWrap wrap() const noexcept { return text_wrap(white_space, word_break, overflow_wrap); }

  friend bool operator==(const TextStyle&, const TextStyle&) noexcept = default;
};

struct VisualStyle {
  uint32_t background = 0u;
  uint32_t border_color = 0u;
  float border_width = 0.0f;
  float border_radius = 0.0f;
  float opacity = 1.0f;
  int32_t z_index = 0;
  uint8_t overflow_x = NVE_OVERFLOW_VISIBLE;
  uint8_t overflow_y = NVE_OVERFLOW_VISIBLE;
  uint8_t visibility = NVE_VISIBILITY_INHERIT;
  uint32_t box_shadows = 0u;      // `ResourceId` (`nve.res.box_shadows`), 0 = none
  uint32_t background_fill = 0u;  // `ResourceId` (gradient fills), 0 = none
};

struct ImageData {
  uint32_t src = 0u;  // `ResourceId` (`nve.res.image_src`)
  std::string_view alt;
  uint8_t fit = NVE_IMAGE_FIT_COVER;
  std::optional<uint32_t> tint;  // packed RGBA8888 when present
  uint16_t intrinsic_width = 0u;
  uint16_t intrinsic_height = 0u;
};

struct TextInputData {
  uint32_t events = 0u;  // `NVE_TEXT_INPUT_EVENT_SET_*` bits
  std::string_view value;
  std::string_view placeholder;
  bool multiline = false;
  bool secure = false;
  bool read_only = false;
  bool required = false;
  uint8_t input_kind = NVE_INPUT_KIND_TEXT;
  uint8_t input_mode = NVE_INPUT_MODE_TEXT;
  std::optional<uint8_t> autofill;
  uint32_t max_length = 0u;
};

struct ScrollData {
  uint32_t events = 0u;  // `NVE_SCROLL_EVENT_SET_*` bits
  uint8_t axes = NVE_SCROLL_AXES_VERTICAL;
  uint8_t scrollbars = NVE_SCROLLBARS_AUTO;
  uint8_t overscroll_behavior_x = NVE_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overscroll_behavior_y = NVE_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overflow_anchor = NVE_OVERFLOW_ANCHOR_AUTO;
  bool paging = false;
  bool bounce = false;
  float requested_x = NAN;  // programmatic target, NaN = unchanged
  float requested_y = NAN;
  uint32_t requested_seq = 0u;
};

struct InteractionData {
  uint32_t events = 0u;  // `NVE_INTERACTION_EVENT_SET_*` bits
  uint8_t cursor = 0u;
  bool disabled = false;
  bool focusable = false;
  std::optional<int16_t> tab_index;
};

struct DragDropData {
  uint32_t events = 0u;  // `NVE_DRAG_DROP_EVENT_SET_*` bits
  bool draggable = false;
  uint8_t accept = 0u;       // `NVE_DRAG_ACCEPT_MASK_*` bits
  uint8_t drop_effect = 0u;  // `NVE_DROP_EFFECT_*`
  std::string_view drag_mime;
  std::string_view drag_data;
};

struct AccessibilityData {
  bool present = false;
  std::optional<uint8_t> role;  // `NVE_ARIA_ROLE_*` when set
  uint8_t level = 0u;
  bool hidden = false;
  std::optional<uint8_t> checked;   // `NVE_ARIA_TRI_STATE_*` when set
  std::optional<uint8_t> selected;  // `NVE_ARIA_TRI_STATE_*` when set
  std::optional<uint8_t> expanded;  // `NVE_ARIA_TRI_STATE_*` when set
  std::optional<uint8_t> pressed;   // `NVE_ARIA_TRI_STATE_*` when set
  std::string_view label;
  std::string_view hint;
  std::string_view value_text;
  float value_now = NAN;
  float value_min = NAN;
  float value_max = NAN;
  bool modal = false;
  std::optional<uint8_t> live;          // `NVE_ARIA_LIVE_*` when set
  std::optional<uint8_t> orientation;   // `NVE_ARIA_ORIENTATION_*` when set
  std::optional<uint8_t> autocomplete;  // `NVE_ARIA_AUTO_COMPLETE_*` when set
  std::optional<uint8_t> has_popup;     // `NVE_ARIA_HAS_POPUP_*` when set
  bool invalid = false;
  bool multiselectable = false;
  bool busy = false;
  uint32_t relations = 0u;  // `ResourceId` (`nve.res.aria_relations`), 0 = none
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
  NveLayoutRect rect{};   // absolute (not scroll-shifted)
  NveLayoutRect local{};  // relative to `parent`'s rect
  /// Content box (inside border and padding) relative to `rect`'s origin: where a host draws
  /// text, images, inputs and canvases (layout rects are border boxes).
  NveLayoutRect content{};
};

/// Everything a view shows for one live node.
struct NodeData : NodeGeometry {
  std::span<const uint32_t> children;  // packed `NodeId`s
  uint32_t layout_events = 0u;         // `NVE_LAYOUT_EVENT_SET_*` bits
  VisualStyle visual;
  TextStyle text_style;
  std::string_view text;
  std::optional<NveTextParagraphView> paragraph;
  ImageData image;
  TextInputData input;
  ScrollData scroll;
  InteractionData interaction;
  DragDropData drag_drop;
  AccessibilityData a11y;
  DebugIdData debug_id;
  std::string_view href;
  /// `true` when `nve.text_input` is attached.
  bool has_text_input = false;
  /// `true` when `nve.image` is attached.
  bool has_image = false;
  /// `true` when `nve.text` is attached.
  bool has_text = false;
  /// `true` when `nve.scroll` is attached (priority-0 container modifier).
  bool has_scroll = false;
  /// `true` when `nve.link` is attached (priority-0 container modifier).
  bool has_link = false;
  /// `is_display_none`: effectively `display: none` under the runtime's cascade.
  bool display_none = false;

  [[nodiscard]] bool is_root() const noexcept { return index == kRootIndex; }
  [[nodiscard]] bool hidden() const noexcept {
    return display_none || visual.visibility == NVE_VISIBILITY_HIDDEN || visual.opacity <= 0.001f;
  }
  [[nodiscard]] bool wants(NveInteractionEvent ev) const noexcept {
    return !interaction.disabled && (interaction.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NveTextInputEvent ev) const noexcept {
    return !interaction.disabled && (input.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NveScrollEvent ev) const noexcept {
    return !interaction.disabled && (scroll.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NveLayoutEvent ev) const noexcept {
    return !interaction.disabled && (layout_events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NveDragDropEvent ev) const noexcept {
    return !interaction.disabled && (drag_drop.events & event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool scrollable() const noexcept {
    return has_scroll || kind == NodeKind::Scroll || visual.overflow_x >= NVE_OVERFLOW_SCROLL ||
           visual.overflow_y >= NVE_OVERFLOW_SCROLL;
  }
};

/// `NVE_ARIA_ROLE_*` of `node`: its explicit `nve.accessibility.role`, else canonical precedence
/// matching Rust `nve_tables::semantics::resolve_node_role`
/// (`TextInput > Link > Image > Scroll > TextContent > Press(Button) > None`).
[[nodiscard]] inline std::optional<uint8_t> aria_role(const NodeData& node) noexcept {
  if (node.a11y.present && node.a11y.role.has_value()) return node.a11y.role;
  if (node.has_text_input || node.kind == NodeKind::TextInput)
    return static_cast<uint8_t>(node.input.input_kind == NVE_INPUT_KIND_SEARCH ? NVE_ARIA_ROLE_SEARCH_BOX : NVE_ARIA_ROLE_TEXT_BOX);
  if (node.has_link || node.kind == NodeKind::Link) return static_cast<uint8_t>(NVE_ARIA_ROLE_LINK);
  if (node.has_image || node.kind == NodeKind::Image) return static_cast<uint8_t>(NVE_ARIA_ROLE_IMAGE);
  if (node.has_scroll || node.kind == NodeKind::Scroll) return static_cast<uint8_t>(NVE_ARIA_ROLE_SCROLL_AREA);
  if (node.has_text || node.kind == NodeKind::Text) return static_cast<uint8_t>(NVE_ARIA_ROLE_TEXT);
  return node.wants(NVE_INTERACTION_EVENT_PRESS) ? std::optional<uint8_t>(static_cast<uint8_t>(NVE_ARIA_ROLE_BUTTON)) : std::nullopt;
}

/// Accessible name of `node`: its explicit label, else its text (Text / paragraph) or alt text (Image).
[[nodiscard]] inline std::string_view accessible_label(const NodeData& node) noexcept {
  if (!node.a11y.label.empty()) return node.a11y.label;
  if (node.kind == NodeKind::Text || node.paragraph.has_value()) return node.text;
  if (node.kind == NodeKind::Image) return node.image.alt;
  return {};
}

/// Every core table a retained-view host renders, bound to one scene.
struct SceneTables {
  BoundTable layout, visual, typography, text, image, text_input, scroll, accessibility, interaction, drag_drop, link,
      debug_id, overlay;

  void bind(const SceneReader& scene) {
    layout.bind(scene, NVE_TABLE_LAYOUT_DESC);
    visual.bind(scene, NVE_TABLE_VISUAL_DESC);
    typography.bind(scene, NVE_TABLE_TYPOGRAPHY_DESC);
    text.bind(scene, NVE_TABLE_TEXT_DESC);
    image.bind(scene, NVE_TABLE_IMAGE_DESC);
    text_input.bind(scene, NVE_TABLE_TEXT_INPUT_DESC);
    scroll.bind(scene, NVE_TABLE_SCROLL_DESC);
    accessibility.bind(scene, NVE_TABLE_ACCESSIBILITY_DESC);
    interaction.bind(scene, NVE_TABLE_INTERACTION_DESC);
    drag_drop.bind(scene, NVE_TABLE_DRAG_DROP_DESC);
    link.bind(scene, NVE_TABLE_LINK_DESC);
    debug_id.bind(scene, NVE_TABLE_DEBUG_ID_DESC);
    overlay.bind(scene, NVE_TABLE_OVERLAY_DESC);
  }

  [[nodiscard]] NodeKind kind_of(const NveNodeRow& row, uint32_t index) const noexcept {
    const auto is = [p = row.primary_slot](const BoundTable& t) { return t.slot() == std::optional<uint32_t>(p); };
    if (is(image)) return NodeKind::Image;
    if (is(text_input)) return NodeKind::TextInput;
    if (is(text)) return NodeKind::Text;
    if (row.primary_slot == NVE_PRIMARY_SLOT_NONE) {
      if (scroll.row_of(index, row)) return NodeKind::Scroll;
      if (link.row_of(index, row)) return NodeKind::Link;
    }
    return NodeKind::View;
  }
};

/// `parent` with node `index`'s explicit typography (word 0 `explicit_bit` on `nve.typography`,
/// matching Rust `ResolvedRow<Typography>`) applied.
[[nodiscard]] inline TextStyle inherit_text_style(const TextStyle& parent, const SceneTables& t,
                                                  const SceneReader& scene, uint32_t index) noexcept {
  const RowRef r = t.typography.at(index);
  if (!r.present()) return parent;
  TextStyle s = parent;
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_COLOR)) s.color = r.bits(NVE_TABLE_TYPOGRAPHY_COLOR);
  // Invalid values keep the inherited one (as the runtime's `resolve_inherited_text`: a `0`
  // size is valid, an explicit `auto` line height resets to `normal`).
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_SIZE)) {
    const float size = r.f32(NVE_TABLE_TYPOGRAPHY_FONT_SIZE);
    if (std::isfinite(size) && size >= 0.0f) s.font_size = size;
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_LINE_HEIGHT)) {
    const LengthValue lh = r.length(NVE_TABLE_TYPOGRAPHY_LINE_HEIGHT);
    if (lh.unit == NVE_LENGTH_AUTO) {
      s.line_height = LengthValue{NVE_LENGTH_AUTO, 0.0f};
    } else if (std::isfinite(lh.value) && lh.value >= 0.0f) {
      s.line_height = lh;
    }
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_LETTER_SPACING)) {
    s.letter_spacing = finite_or(r.f32(NVE_TABLE_TYPOGRAPHY_LETTER_SPACING), s.letter_spacing);
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_FAMILY)) s.font_family = r.str(NVE_TABLE_TYPOGRAPHY_FONT_FAMILY, scene);
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_MAX_LINES)) {
    s.max_lines = r.opt_u32(NVE_TABLE_TYPOGRAPHY_MAX_LINES).value_or(0u);
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT)) {
    s.font_weight = static_cast<uint16_t>(r.bits(NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_FONT_STYLE)) {
    s.font_style = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_FONT_STYLE));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE)) {
    s.white_space = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_WHITE_SPACE));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_WORD_BREAK)) {
    s.word_break = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_WORD_BREAK));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_OVERFLOW_WRAP)) {
    s.overflow_wrap = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_OVERFLOW_WRAP));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN)) {
    s.text_align = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_TEXT_ALIGN));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_TEXT_DECORATION)) {
    s.text_decoration = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_TEXT_DECORATION));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_VERTICAL_ALIGN)) {
    s.vertical_align = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_VERTICAL_ALIGN));
  }
  if (r.is_explicit(NVE_TABLE_TYPOGRAPHY_USER_SELECT)) {
    s.user_select = static_cast<uint8_t>(r.bits(NVE_TABLE_TYPOGRAPHY_USER_SELECT));
  }
  return s;
}

/// Node `index` is effectively `display: none` (`box_kinds` fact `NONE`) under the runtime's
/// cascade (`show_on`, `@media`, `@container`, state rules, a hidden `nve.text_input`, a closed
/// `nve.overlay`); its hidden native view hides its subtree.
[[nodiscard]] inline bool is_display_none(const SceneReader& scene, uint32_t index) noexcept {
  return scene.box_kind(index) == NVE_BOX_KIND_NONE;
}

/// Non-root node `index` is effectively `display: contents` (`box_kinds` fact `CONTENTS`): it
/// generates no box and gets no native view; its children are laid out, painted, hit-tested and
/// attached as children of its nearest box-generating ancestor. The root always generates the
/// viewport box.
[[nodiscard]] inline bool is_display_contents(const SceneReader& scene, uint32_t index) noexcept {
  return index != kRootIndex && scene.box_kind(index) == NVE_BOX_KIND_CONTENTS;
}

/// Packed `NodeId` of the nearest box-generating ancestor of live node `index` whose row is
/// `row` (`NodeGeometry::parent`), 0 for the root.
[[nodiscard]] inline uint32_t box_parent(const SceneReader& scene, uint32_t index, const NveNodeRow& row) noexcept {
  if (index == kRootIndex) return 0u;
  uint32_t parent = row.parent;
  // Bounded: a malformed parent cycle cannot spin.
  for (uint32_t hops = 0u; parent != 0u && hops < scene.node_capacity(); ++hops) {
    const uint32_t p = node_index(parent);
    const NveNodeRow* prow = is_display_contents(scene, p) ? scene.row(p) : nullptr;
    if (prow == nullptr) return parent;
    parent = prow->parent;
  }
  return parent;
}

namespace detail {
/// Fills `g` from `row` of node `index` (`kind` before the text-wrapper rule).
inline void read_geometry_row(const SceneReader& scene, const SceneTables& t, uint32_t index,
                              const NveNodeRow& row, const RowRef& l, const RowRef& v, NodeGeometry& g) noexcept {
  g.index = index;
  g.id = make_node_id(index, row.generation);
  g.kind = t.kind_of(row, index);
  const NveOverlayItem* ov =
      scene.top_layer_state(g.id) == NVE_TOP_LAYER_STATE_HOISTED ? scene.top_layer().find(g.id) : nullptr;
  const NveLayoutRect* parent_rect = nullptr;
  if (ov != nullptr) {
    g.parent = 0u;
    g.rect = sealed_rect(NveLayoutRect{ov->x, ov->y, ov->width, ov->height});
    g.local = g.rect;
    parent_rect = scene.rect(kRootIndex);
  } else {
    g.parent = box_parent(scene, index, row);
    g.rect = sealed_rect(*scene.rect(index));
    g.local = g.rect;
    parent_rect = g.parent != 0u ? scene.rect(node_index(g.parent)) : nullptr;
    if (parent_rect != nullptr) {
      const NveLayoutRect parent = sealed_rect(*parent_rect);
      g.local.x = finite_or(g.local.x - parent.x, 0.0f);  // FLT_MAX - -FLT_MAX overflows
      g.local.y = finite_or(g.local.y - parent.y, 0.0f);
    }
  }
  // Content box: border (`nve.visual.border_width`, all sides) + padding. Percent padding resolves
  // against the containing block's width on every side, as in CSS and the runtime's layout.
  const float basis = parent_rect != nullptr ? sealed_rect(*parent_rect).width : g.rect.width;  // root: viewport
  const auto pad = [&](NveFieldSpec f) {
    const LengthValue len = l.length(f);
    return extent(len.unit == NVE_LENGTH_POINTS ? len.value : len.unit == NVE_LENGTH_PERCENT ? basis * len.value / 100.0f : 0.0f);
  };
  const float border = extent(v.f32(NVE_TABLE_VISUAL_BORDER_WIDTH));
  const float left = border + pad(NVE_TABLE_LAYOUT_PADDING_LEFT);
  const float top = border + pad(NVE_TABLE_LAYOUT_PADDING_TOP);
  const float right = border + pad(NVE_TABLE_LAYOUT_PADDING_RIGHT);
  const float bottom = border + pad(NVE_TABLE_LAYOUT_PADDING_BOTTOM);
  g.content = NveLayoutRect{left, top, std::max(0.0f, g.rect.width - left - right),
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
  const NveNodeRow* row = scene.row(index);
  if (row == nullptr) return std::nullopt;
  NodeGeometry g;
  detail::read_geometry_row(scene, t, index, *row, t.layout.at(index, *row), t.visual.at(index, *row), g);
  return g;
}

/// Decodes only the 5 chrome tables (`Layout`, `Visual`, `Interaction`, `Accessibility`,
/// `DragDrop`, plus `link` presence bit) for component-managed nodes, skipping text/image/input/scroll.
[[nodiscard]] inline NodeData read_node_chrome(const SceneReader& scene, const SceneTables& t, uint32_t index) noexcept {
  NodeData n;
  const NveNodeRow* row = scene.row(index);
  if (row == nullptr) return n;
  const RowRef l = t.layout.at(index, *row);
  const RowRef v = t.visual.at(index, *row);
  detail::read_geometry_row(scene, t, index, *row, l, v, n);
  n.kind = NodeKind::View;
  n.layout_events = l.events(NVE_TABLE_LAYOUT_EVENTS_WORD);
  n.display_none = is_display_none(scene, index);
  n.visual = VisualStyle{v.bits(NVE_TABLE_VISUAL_BACKGROUND),
                         v.bits(NVE_TABLE_VISUAL_BORDER_COLOR),
                         extent(v.f32(NVE_TABLE_VISUAL_BORDER_WIDTH)),
                         extent(v.f32(NVE_TABLE_VISUAL_BORDER_RADIUS)),
                         std::clamp(finite_or(v.f32(NVE_TABLE_VISUAL_OPACITY), 1.0f), 0.0f, 1.0f),
                         v.i32(NVE_TABLE_VISUAL_Z_INDEX),
                         static_cast<uint8_t>(v.bits(NVE_TABLE_VISUAL_OVERFLOW_X)),
                         static_cast<uint8_t>(v.bits(NVE_TABLE_VISUAL_OVERFLOW_Y)),
                         n.display_none ? static_cast<uint8_t>(NVE_VISIBILITY_HIDDEN)
                                        : static_cast<uint8_t>(v.bits(NVE_TABLE_VISUAL_VISIBILITY)),
                         v.bits(NVE_TABLE_VISUAL_BOX_SHADOWS),
                         v.bits(NVE_TABLE_VISUAL_BACKGROUND_FILL)};
  if (const RowRef r = t.interaction.at(index, *row); r.present()) {
    const std::optional<int32_t> tab = r.opt_i32(NVE_TABLE_INTERACTION_TAB_INDEX);
    n.interaction = InteractionData{r.events(NVE_TABLE_INTERACTION_EVENTS_WORD),
                                    static_cast<uint8_t>(r.bits(NVE_TABLE_INTERACTION_CURSOR)),
                                    r.boolean(NVE_TABLE_INTERACTION_DISABLED),
                                    r.boolean(NVE_TABLE_INTERACTION_FOCUSABLE),
                                    tab ? std::optional<int16_t>(static_cast<int16_t>(*tab)) : std::nullopt};
  }
  if (const RowRef r = t.drag_drop.at(index, *row); r.present()) {
    n.drag_drop = DragDropData{r.events(NVE_TABLE_DRAG_DROP_EVENTS_WORD),
                               r.boolean(NVE_TABLE_DRAG_DROP_DRAGGABLE),
                               static_cast<uint8_t>(r.bits(NVE_TABLE_DRAG_DROP_ACCEPT)),
                               static_cast<uint8_t>(r.bits(NVE_TABLE_DRAG_DROP_DROP_EFFECT)),
                               r.str(NVE_TABLE_DRAG_DROP_DRAG_MIME, scene),
                               r.str(NVE_TABLE_DRAG_DROP_DRAG_DATA, scene)};
  }
  if (const RowRef r = t.accessibility.at(index, *row); r.present()) {
    n.a11y = AccessibilityData{true,
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_ROLE),
                               static_cast<uint8_t>(r.opt_u32(NVE_TABLE_ACCESSIBILITY_LEVEL).value_or(0u)),
                               r.boolean(NVE_TABLE_ACCESSIBILITY_HIDDEN),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_CHECKED),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_SELECTED),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_EXPANDED),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_PRESSED),
                               r.str(NVE_TABLE_ACCESSIBILITY_LABEL, scene),
                               r.str(NVE_TABLE_ACCESSIBILITY_HINT, scene),
                               r.str(NVE_TABLE_ACCESSIBILITY_VALUE_TEXT, scene),
                               detail::opt_finite_or_nan(r, NVE_TABLE_ACCESSIBILITY_VALUE_NOW),
                               detail::opt_finite_or_nan(r, NVE_TABLE_ACCESSIBILITY_VALUE_MIN),
                               detail::opt_finite_or_nan(r, NVE_TABLE_ACCESSIBILITY_VALUE_MAX),
                               r.boolean(NVE_TABLE_ACCESSIBILITY_MODAL),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_LIVE),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_ORIENTATION),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_AUTOCOMPLETE),
                               detail::opt_u8(r, NVE_TABLE_ACCESSIBILITY_HAS_POPUP),
                               r.boolean(NVE_TABLE_ACCESSIBILITY_INVALID),
                               r.boolean(NVE_TABLE_ACCESSIBILITY_MULTISELECTABLE),
                               r.boolean(NVE_TABLE_ACCESSIBILITY_BUSY),
                               r.bits(NVE_TABLE_ACCESSIBILITY_RELATIONS)};
  }
  n.has_link = t.link.has(index);
  return n;
}

/// Decodes live node `index` (a default `NodeData` when it has no row). `text_style` is its
/// resolved (inherited) style.
[[nodiscard]] inline NodeData read_node(const SceneReader& scene, const SceneTables& t, uint32_t index,
                                        const TextStyle& text_style) noexcept {
  NodeData n = read_node_chrome(scene, t, index);
  const NveNodeRow* row = scene.row(index);
  if (row == nullptr) return n;
  n.kind = t.kind_of(*row, index);
  n.children = scene.node_children(index).value_or(std::span<const uint32_t>());
  n.paragraph = scene.paragraph_view(index);
  const RowRef tr = t.text.at(index, *row);
  n.has_text = tr.present();
  n.text = n.paragraph ? str_view(n.paragraph->text) : tr.str(NVE_TABLE_TEXT_TEXT, scene);
  n.text_style = text_style;

  if (const RowRef r = t.image.at(index, *row); r.present()) {
    n.has_image = true;
    const std::optional<Rgba> tint = r.opt_color(NVE_TABLE_IMAGE_TINT);
    n.image = ImageData{r.bits(NVE_TABLE_IMAGE_SRC),
                        r.str(NVE_TABLE_IMAGE_ALT, scene),
                        static_cast<uint8_t>(r.bits(NVE_TABLE_IMAGE_FIT)),
                        tint ? std::optional<uint32_t>(tint->packed) : std::nullopt,
                        static_cast<uint16_t>(r.opt_u32(NVE_TABLE_IMAGE_INTRINSIC_WIDTH).value_or(0u)),
                        static_cast<uint16_t>(r.opt_u32(NVE_TABLE_IMAGE_INTRINSIC_HEIGHT).value_or(0u))};
  }
  if (const RowRef r = t.text_input.at(index, *row); r.present()) {
    n.has_text_input = true;
    n.input = TextInputData{r.events(NVE_TABLE_TEXT_INPUT_EVENTS_WORD),
                            r.str(NVE_TABLE_TEXT_INPUT_VALUE, scene),
                            r.str(NVE_TABLE_TEXT_INPUT_PLACEHOLDER, scene),
                            r.boolean(NVE_TABLE_TEXT_INPUT_MULTILINE),
                            r.boolean(NVE_TABLE_TEXT_INPUT_SECURE),
                            r.boolean(NVE_TABLE_TEXT_INPUT_READ_ONLY),
                            r.boolean(NVE_TABLE_TEXT_INPUT_REQUIRED),
                            static_cast<uint8_t>(r.bits(NVE_TABLE_TEXT_INPUT_INPUT_KIND)),
                            static_cast<uint8_t>(r.bits(NVE_TABLE_TEXT_INPUT_INPUT_MODE)),
                            detail::opt_u8(r, NVE_TABLE_TEXT_INPUT_AUTOFILL),
                            r.opt_u32(NVE_TABLE_TEXT_INPUT_MAX_LENGTH).value_or(0u)};
  }
  if (const RowRef r = t.scroll.at(index, *row); r.present()) {
    n.has_scroll = true;
    n.scroll = ScrollData{r.events(NVE_TABLE_SCROLL_EVENTS_WORD),
                          static_cast<uint8_t>(r.bits(NVE_TABLE_SCROLL_AXES)),
                          static_cast<uint8_t>(r.bits(NVE_TABLE_SCROLL_SCROLLBARS)),
                          static_cast<uint8_t>(r.bits(NVE_TABLE_SCROLL_OVERSCROLL_BEHAVIOR_X)),
                          static_cast<uint8_t>(r.bits(NVE_TABLE_SCROLL_OVERSCROLL_BEHAVIOR_Y)),
                          static_cast<uint8_t>(r.bits(NVE_TABLE_SCROLL_OVERFLOW_ANCHOR)),
                          r.boolean(NVE_TABLE_SCROLL_PAGING),
                          r.boolean(NVE_TABLE_SCROLL_BOUNCE),
                          detail::opt_finite_or_nan(r, NVE_TABLE_SCROLL_REQUESTED_SCROLL_X),
                          detail::opt_finite_or_nan(r, NVE_TABLE_SCROLL_REQUESTED_SCROLL_Y),
                          r.bits(NVE_TABLE_SCROLL_REQUESTED_SCROLL_SEQ)};
  }
  if (const RowRef r = t.debug_id.at(index, *row); r.present()) {
    n.debug_id = DebugIdData{r.str(NVE_TABLE_DEBUG_ID_TEST_ID, scene), r.str(NVE_TABLE_DEBUG_ID_ID, scene),
                             r.str(NVE_TABLE_DEBUG_ID_SLOT, scene)};
  }
  if (const RowRef r = t.link.at(index, *row); r.present()) {
    n.has_link = true;
    n.href = r.str(NVE_TABLE_LINK_HREF, scene);
  }
  return n;
}

/// Zero-allocation lookup of the nearest inherited `nve.typography.color` along `idx`'s ancestors.
[[nodiscard]] inline uint32_t resolve_inherited_text_color(const SceneReader& scene, const SceneTables& t, uint32_t idx) noexcept {
  for (uint32_t cur = idx, depth = 0u; depth < scene.node_capacity() && scene.is_live(cur); ++depth) {
    if (const RowRef r = t.typography.at(cur); r.present() && r.is_explicit(NVE_TABLE_TYPOGRAPHY_COLOR)) return r.bits(NVE_TABLE_TYPOGRAPHY_COLOR);
    const NveNodeRow* row = scene.row(cur);
    if (row == nullptr || row->parent == 0u || node_index(row->parent) == cur) break;
    cur = node_index(row->parent);
  }
  return 0xFF000000u;
}

}  // namespace nve::host
