#import <nv/apple/scene_nodes.h>
#import <nv/apple/component_view_base.h>
#include <nv/host/box_shape.hpp>
#include <nv/host/core_resources.hpp>

#import <objc/runtime.h>

#include <algorithm>
#include <atomic>
#include <cmath>

namespace nv::apple {

using nv::host::NodeData;

static A11yRole role_for_aria(uint8_t aria) noexcept {
  switch (aria) {
    case NV_ARIA_ROLE_BUTTON: return A11yRole::Button;
    case NV_ARIA_ROLE_LINK: return A11yRole::Link;
    case NV_ARIA_ROLE_HEADING: return A11yRole::Header;
    case NV_ARIA_ROLE_TEXT: return A11yRole::Text;
    case NV_ARIA_ROLE_IMAGE: return A11yRole::Image;
    case NV_ARIA_ROLE_TEXT_BOX:
    case NV_ARIA_ROLE_SEARCH_BOX: return A11yRole::TextBox;
    case NV_ARIA_ROLE_SCROLL_AREA: return A11yRole::ScrollArea;
    case NV_ARIA_ROLE_LIST: return A11yRole::List;
    case NV_ARIA_ROLE_LIST_ITEM: return A11yRole::ListItem;
    case NV_ARIA_ROLE_TREE: return A11yRole::Tree;
    case NV_ARIA_ROLE_TREE_ITEM: return A11yRole::TreeItem;
    case NV_ARIA_ROLE_CHECKBOX: return A11yRole::CheckBox;
    case NV_ARIA_ROLE_SWITCH: return A11yRole::Switch;
    case NV_ARIA_ROLE_RADIO: return A11yRole::Radio;
    case NV_ARIA_ROLE_SLIDER: return A11yRole::Slider;
    case NV_ARIA_ROLE_PROGRESS_BAR: return A11yRole::ProgressBar;
    case NV_ARIA_ROLE_PRESENTATION: return A11yRole::None;
    default: return A11yRole::Group;
  }
}

static uint8_t line_height_unit_from_length(uint8_t unit) noexcept {
  if (unit == NV_LENGTH_POINTS) return NV_LINE_HEIGHT_POINTS;
  if (unit == NV_LENGTH_PERCENT) return NV_LINE_HEIGHT_PERCENT;
  return NV_LINE_HEIGHT_AUTO;
}

NodeKind node_kind(const NodeData &n) noexcept {
  switch (n.kind) {
    case nv::host::NodeKind::Scroll: return NodeKind::Scroll;
    case nv::host::NodeKind::Text: return NodeKind::Text;
    case nv::host::NodeKind::View: return NodeKind::Container;
  }
  return NodeKind::Container;
}

NodeView node_view(const NodeData &n) {
  NodeView v;
  v.node_id = n.id;
  v.frame = CGRectMake(n.rect.x, n.rect.y, n.rect.width, n.rect.height);

  NodeStyle &s = v.style;
  s.background_rgba = n.visual.background;
  s.background_fill_res = n.visual.background_fill;
  s.border_rgba = n.visual.border_color;
  s.border_width = std::max(0.0f, n.visual.border_width);
  s.border_style = n.visual.border_style;
  s.border_radius = std::max(0.0f, n.visual.border_radius);
  s.corner_curve = n.visual.corner_curve;
  s.border_corner_join = n.visual.border_corner_join;
  s.is_rtl = n.is_rtl;
  s.box_borders_res = n.visual.box_borders;
  const bool follow_curve = s.border_corner_join == NV_BORDER_CORNER_JOIN_FOLLOW_CURVE;
  s.resolved_borders = nv::host::resolve_box_borders(
      s.border_width, s.border_rgba, s.border_style, nullptr, s.is_rtl, follow_curve);
  s.clip_path_res = n.visual.clip_path;
  s.border_shape_res = n.visual.border_shape;
  s.box_shadows_res = n.visual.box_shadows;
  s.filter_res = n.visual.filter;
  s.backdrop_filter_res = n.visual.backdrop_filter;
  s.mix_blend_mode = n.visual.mix_blend_mode;
  s.mask_image_res = n.visual.mask_image;
  s.outline_rgba = n.visual.outline_color;
  s.outline_width = std::max(0.0f, n.visual.outline_width);
  s.outline_offset = std::isfinite(n.visual.outline_offset) ? n.visual.outline_offset : 0.0f;
  s.outline_style = n.visual.outline_style;
  s.opacity = std::clamp(n.visual.opacity, 0.0f, 1.0f);
  s.z_index = n.visual.z_index;
  s.clips_children = n.has_scroll || n.kind == nv::host::NodeKind::Scroll ||
                     n.visual.overflow_x != NV_OVERFLOW_VISIBLE || n.visual.overflow_y != NV_OVERFLOW_VISIBLE;
  s.visible = !n.display_none && !n.visibility_hidden;
  s.display_none = n.display_none;
  s.pointer_events_none = n.pointer_events_none;
  s.hit_outset = n.interaction.hit_outset;
  s.text_rgba = n.text_style.color;
  s.font_family.assign(n.text_style.font_family);
  if (std::isfinite(n.text_style.font_size) && n.text_style.font_size > 0.0f) s.font_size = n.text_style.font_size;
  s.font_weight = n.text_style.font_weight;
  s.italic = n.text_style.font_style != NV_FONT_STYLE_NORMAL;
  s.letter_spacing = std::isfinite(n.text_style.letter_spacing) ? n.text_style.letter_spacing : 0.0f;
  s.line_height_unit = line_height_unit_from_length(n.text_style.line_height.unit);
  s.line_height = std::isfinite(n.text_style.line_height.value) ? n.text_style.line_height.value : 0.0f;
  s.text_align = n.text_style.text_align;
  s.max_lines = n.text_style.max_lines;
  s.text_decoration = NvAppleTextDecoration{.lines = n.text_style.text_decoration, .style = n.text_style.text_decoration_style};
  if (n.text_style.text_decoration_color.has_value()) {
    s.text_decoration.set |= NV_TEXT_DECORATION_SET_COLOR;
    s.text_decoration.rgba = *n.text_style.text_decoration_color;
  }
  if (const auto thick = nv::host::resolve_decoration_length(n.text_style.text_decoration_thickness, s.font_size, true)) {
    s.text_decoration.set |= NV_TEXT_DECORATION_SET_THICKNESS;
    s.text_decoration.thickness = *thick == 0.0f ? 0.0f : *thick;
  }
  if (const auto off = nv::host::resolve_decoration_length(n.text_style.text_underline_offset, s.font_size, false)) {
    s.text_decoration.set |= NV_TEXT_DECORATION_SET_OFFSET;
    s.text_decoration.offset = *off == 0.0f ? 0.0f : *off;
  }
  s.white_space = n.text_style.white_space;
  s.word_break = n.text_style.word_break;
  s.overflow_wrap = n.text_style.overflow_wrap;
  s.user_select = n.text_style.user_select;
  s.font_family_res = n.text_style.font_family_res;
  s.font_variations_res = n.text_style.font_variations;
  s.font_features_res = n.text_style.font_features;

  NodeSemantics &a = v.semantics;
  switch (n.kind) {
    case nv::host::NodeKind::Scroll:
      v.kind = NodeKind::Scroll;
      v.scroll_axes = n.scroll.axes;
      v.scrollbars = n.scroll.scrollbars;
      v.overscroll_behavior_x = n.scroll.overscroll_behavior_x;
      v.overscroll_behavior_y = n.scroll.overscroll_behavior_y;
      v.scroll_requested_seq = n.scroll.requested_seq;
      v.scroll_fading_edge_length = n.scroll.fading_edge_length;
      v.scroll_bounce = n.scroll.bounce;
      v.scroll_paging = n.scroll.paging;
      v.scroll_snap_axis = n.scroll.scroll_snap_axis;
      v.scroll_snap_strictness = n.scroll.scroll_snap_strictness;
      v.scroll_keyboard_dismiss_mode = n.scroll.keyboard_dismiss_mode;
      v.scroll_events = n.scroll.events;
      break;
    case nv::host::NodeKind::Text:
      v.kind = NodeKind::Text;
      v.text = n.text;
      if (n.paragraph.has_value() && n.paragraph->run_count > 0u) {
        if (n.paragraph->run_count == 1u && n.paragraph->runs != nullptr) {
          s.text_decoration = nv_apple_text_run_decoration(&n.paragraph->runs[0]);
        }
        v.attributed_text = attributed_string_for_paragraph(*n.paragraph);
      }
      // Screen readers get the logical text, never the painted `text-overflow` cut.
      a.text = n.full_text;
      a.label = a.text;
      break;
    case nv::host::NodeKind::View:
      break;
  }
  v.interactive = n.wants(NV_INTERACTION_EVENT_PRESS);
  v.drag_events = n.drag_drop.events;
  v.drag_accept = n.drag_drop.accept;
  v.drop_effect = n.drag_drop.drop_effect;
  // Single-source canonical role precedence via `nv::host::aria_role` (matches Rust `resolve_node_role`).
  a.explicit_role = n.a11y.present && n.a11y.role.has_value();
  if (const auto role = nv::host::aria_role(n)) {
    if (a.explicit_role) a.role = role_for_aria(*role);
    else if (*role == NV_ARIA_ROLE_TEXT) a.role = s.font_size >= 20.0f ? A11yRole::Header : A11yRole::Text;
    else if (*role != NV_ARIA_ROLE_BUTTON || v.kind == NodeKind::Container) a.role = role_for_aria(*role);
  }
  a.disabled = a.disabled || n.interaction.disabled;
  a.focusable = !a.disabled && (n.interaction.focusable || v.interactive ||
                                (n.interaction.tab_index.has_value() && *n.interaction.tab_index >= 0));
  a.keep_focus_on_press = n.interaction.keep_focus_on_press;
  a.has_children = !n.children.empty();

  if (n.a11y.present) {
    if (!n.a11y.label.empty()) {
      a.label = n.a11y.label;
      a.has_explicit_label = true;
    }
    a.hint = n.a11y.hint;
    a.key_shortcuts = n.a11y.key_shortcuts;
    a.value = n.a11y.value_text;
    a.has_explicit_value = !a.value.empty();
    if (std::isfinite(n.a11y.value_now)) a.value_now = n.a11y.value_now;
    if (std::isfinite(n.a11y.value_min)) a.value_min = n.a11y.value_min;
    if (std::isfinite(n.a11y.value_max)) a.value_max = n.a11y.value_max;
    a.hidden = n.a11y.hidden || n.a11y.until_found || n.interaction.inert || n.display_none || n.visibility_hidden;
    a.modal = n.a11y.modal;
    a.required = n.a11y.required;
    a.current = n.a11y.current;
    a.selected = n.a11y.selected;
    a.checked = n.a11y.checked;
    a.expanded = n.a11y.expanded;
    a.live = n.a11y.live;
    a.pos_in_set = n.a11y.pos_in_set;
    a.set_size = n.a11y.set_size;
    a.list_item_count = n.a11y.list_item_count;
  } else if (n.interaction.inert) {
    a.hidden = true;
  }
  return v;
}

namespace {

#if !TARGET_OS_OSX
uint8_t resolved_user_select(const nv::host::SceneReader &scene,
                             const nv::host::SceneTables &tables,
                             uint32_t index) noexcept {
  return nv::host::nearest_answer(scene, index, [&](uint32_t i, const NvNodeRow &) -> std::optional<uint8_t> {
    const nv::host::RowRef r = tables.typography.at(i);
    if (!r.present() || !r.is_explicit(NV_TABLE_TYPOGRAPHY_USER_SELECT)) return std::nullopt;
    return static_cast<uint8_t>(r.bits(NV_TABLE_TYPOGRAPHY_USER_SELECT));
  }).value_or(static_cast<uint8_t>(NV_USER_SELECT_AUTO));
}
#endif

bool has_hidden_a11y_ancestor(const nv::host::SceneReader &scene,
                              const nv::host::SceneTables &tables,
                              uint32_t index) noexcept {
  const NvNodeRow *row = scene.row(index);
  if (row == nullptr || index == nv::host::kRootIndex) return false;
  return nv::host::nearest_answer(scene, nv::host::node_index(row->parent), [&](uint32_t i, const NvNodeRow &) {
    const nv::host::RowRef a11y = tables.accessibility.at(i), inter = tables.interaction.at(i);
    const bool is_hidden = (a11y.present() && (a11y.bits(NV_TABLE_ACCESSIBILITY_HIDDEN) != 0u ||
                                               a11y.bits(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND) != 0u)) ||
                           (inter.present() && inter.bits(NV_TABLE_INTERACTION_INERT) != 0u);
    return is_hidden ? std::optional<bool>(true) : std::nullopt;
  }).value_or(false);
}

}  // namespace

NodeView node_view_with_semantics(const nv::host::SceneReader &scene,
                                  const nv::host::SceneTables &tables,
                                  const nv::host::NodeData &d,
                                  ResourceSpanProvider span_resources) {
  NodeView v = node_view(d);
  if (!v.semantics.hidden && has_hidden_a11y_ancestor(scene, tables, d.index)) v.semantics.hidden = true;
  if (!v.semantics.hidden) {
    thread_local nv::host::AccNameScratch acc_scratch;
    std::string_view labelled_by;
    std::optional<nv::host::AriaRelations> rels;
    if (d.a11y.relations != 0u && span_resources) {
      const auto bytes = span_resources(d.a11y.relations, nv::host::kAriaRelationsKind.value);
      rels = nv::host::decode_aria_relations(bytes);
      if (rels.has_value()) labelled_by = rels->labelled_by;
    }
    const bool filtered_para =
        d.paragraph.has_value() &&
        nv::host::detail::has_hidden_inline_descendant(scene, tables, d.index, acc_scratch.inline_stack);
    if (filtered_para) {
      nv::host::collect_filtered_text_content_into(scene, tables, d.index, v.semantics.text, acc_scratch);
      if (!labelled_by.empty() || !v.semantics.has_explicit_label) {
        std::string computed;
        nv::host::compute_accessible_name_into(scene, tables, d.index, computed, acc_scratch, labelled_by);
        v.semantics.label = std::move(computed);
      }
    } else if (!labelled_by.empty() ||
               (v.semantics.label.empty() && d.kind != nv::host::NodeKind::Text &&
                !d.paragraph.has_value() && nv::host::role_supports_name_from_content(nv::host::aria_role(d)))) {
      std::string computed;
      nv::host::compute_accessible_name_into(scene, tables, d.index, computed, acc_scratch, labelled_by);
      if (!computed.empty()) v.semantics.label = std::move(computed);
    }
  }
  if (v.semantics.role == A11yRole::ListItem && v.semantics.has_children) {
    std::vector<uint32_t> stack;
    const auto root_kids = scene.node_children(d.index).value_or(std::span<const uint32_t>());
    stack.assign(root_kids.begin(), root_kids.end());
    uint32_t visited = 0u;
    const uint32_t cap = scene.node_capacity();
    while (!stack.empty() && visited < cap) {
      const uint32_t cid = stack.back();
      stack.pop_back();
      const uint32_t ci = nv::host::node_index(cid);
      if (ci == 0u || ci >= cap || !scene.is_live(ci) || scene.box_kind(ci) == NV_BOX_KIND_NONE) continue;
      ++visited;
      const auto ar = tables.accessibility.at(ci);
      if (ar.present() && (ar.boolean(NV_TABLE_ACCESSIBILITY_HIDDEN) || ar.boolean(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND))) continue;
      const auto ir = tables.interaction.at(ci);
      if (ir.present() && ir.boolean(NV_TABLE_INTERACTION_INERT)) continue;
      const auto vr = tables.visual.at(ci);
      if (vr.present() && static_cast<uint8_t>(vr.bits(NV_TABLE_VISUAL_VISIBILITY)) == NV_VISIBILITY_HIDDEN) continue;
      const auto opt_role = ar.present() ? ar.opt_u32(NV_TABLE_ACCESSIBILITY_ROLE) : std::nullopt;
      const bool role_blocks =
          opt_role.has_value() &&
          (*opt_role == NV_ARIA_ROLE_LIST || *opt_role == NV_ARIA_ROLE_TREE || *opt_role == NV_ARIA_ROLE_LIST_ITEM ||
           *opt_role == NV_ARIA_ROLE_BUTTON || *opt_role == NV_ARIA_ROLE_LINK || *opt_role == NV_ARIA_ROLE_TEXT_BOX ||
           *opt_role == NV_ARIA_ROLE_SEARCH_BOX || *opt_role == NV_ARIA_ROLE_CHECKBOX || *opt_role == NV_ARIA_ROLE_SWITCH ||
           *opt_role == NV_ARIA_ROLE_RADIO || *opt_role == NV_ARIA_ROLE_SLIDER || *opt_role == NV_ARIA_ROLE_TAB ||
           *opt_role == NV_ARIA_ROLE_MENU_ITEM || *opt_role == NV_ARIA_ROLE_OPTION);
      const auto opt_tab = ir.present() ? ir.opt_i32(NV_TABLE_INTERACTION_TAB_INDEX) : std::nullopt;
      const bool inter_blocks =
          ir.present() && !ir.boolean(NV_TABLE_INTERACTION_DISABLED) &&
          ((ir.events(NV_TABLE_INTERACTION_EVENTS_WORD) & NV_INTERACTION_EVENT_SET_PRESS) != 0u ||
           ir.boolean(NV_TABLE_INTERACTION_FOCUSABLE) ||
           (opt_tab.has_value() && *opt_tab >= 0));
      if (role_blocks || inter_blocks) {
        v.semantics.has_blocking_list_descendant = true;
        break;
      }
      const auto kids = scene.node_children(ci).value_or(std::span<const uint32_t>());
      stack.insert(stack.end(), kids.begin(), kids.end());
    }
  }
  return v;
}

NodeChrome read_node_chrome(const nv::host::SceneReader &scene, const nv::host::SceneTables &tables,
                            uint32_t index, bool resolve_typography,
                            ResourceSpanProvider span_resources) {
  nv::host::NodeData d = nv::host::read_node_chrome(scene, tables, index);
  if (resolve_typography) d.text_style = nv::host::resolve_inherited_text_style(scene, tables, index);
  NodeView v = node_view_with_semantics(scene, tables, d, span_resources);
  return NodeChrome{std::move(d), std::move(v)};
}

uint16_t core_node_subtag(const nv::host::SceneReader &scene,
                          const nv::host::SceneTables &tables,
                          uint32_t index) noexcept {
  const NvNodeRow *row = scene.row(index);
  if (row == nullptr) return 0u;
  NodeKind kind = NodeKind::Container;
  switch (tables.kind_of(*row, index)) {
    case nv::host::NodeKind::Scroll: kind = NodeKind::Scroll; break;
    case nv::host::NodeKind::Text: kind = NodeKind::Text; break;
    case nv::host::NodeKind::View: kind = NodeKind::Container; break;
  }
  bool selectable = false;
#if !TARGET_OS_OSX
  if (kind == NodeKind::Text) {
    const uint8_t us = resolved_user_select(scene, tables, index);
    selectable = (us == NV_USER_SELECT_TEXT || us == NV_USER_SELECT_ALL);
  }
#endif
  return static_cast<uint16_t>(static_cast<uint16_t>(kind) | (selectable ? 0x400u : 0u));
}

namespace {

template <class FetchBoxShapeFn, class FetchMaskImageFn, class FetchSpanFn>
void resolve_node_style_resources_impl(NodeView &v,
                                       FetchBoxShapeFn &&fetch_box_shape,
                                       FetchMaskImageFn &&fetch_mask_image,
                                       FetchSpanFn &&fetch_span,
                                       const NvTextParagraphView *_Nullable para) {
  // `clip_path` and `border_shape` are both `nv.res.box_shape` resources.
  fetch_box_shape(v.style.clip_path_res, v.style.clip_path_bytes, v.style.clip_path_owner);
  fetch_box_shape(v.style.border_shape_res, v.style.border_shape_bytes, v.style.border_shape_owner);
  fetch_mask_image(v.style.mask_image_res, v.style.mask_image_bytes, v.style.mask_image_owner);
  if (v.style.box_borders_res != 0u) {
    const auto bytes = fetch_span(v.style.box_borders_res, nv::host::kBoxBordersKind.value);
    if (const auto decoded = nv::host::decode_box_borders(bytes)) {
      const bool follow_curve = v.style.border_corner_join == NV_BORDER_CORNER_JOIN_FOLLOW_CURVE;
      v.style.resolved_borders = nv::host::resolve_box_borders(
          v.style.border_width, v.style.border_rgba, v.style.border_style, &*decoded, v.style.is_rtl, follow_curve);
    }
  }
  if (v.style.box_shadows_res != 0u) {
    nv::host::assign_box_shadows(v.style.box_shadows, fetch_span(v.style.box_shadows_res, nv::host::kBoxShadowsKind.value));
  }
  const auto read_filter = [&](uint32_t res_id) {
    return nv::host::read_filter_stages(fetch_span(res_id, nv::host::kFilterListKind.value));
  };
  v.style.filter = read_filter(v.style.filter_res);
  v.style.backdrop_filter = read_filter(v.style.backdrop_filter_res);
  if (v.style.background_fill_res != 0u) {
    const auto bytes = fetch_span(v.style.background_fill_res, nv::host::kBackgroundFillKind.value);
    if (!bytes.empty()) {
      if (auto fill = nv::host::decode_background_fill(bytes)) {
        if (fill->kind == nv::host::BackgroundFill::Kind::WideSolid) {
          v.style.background_wide_color = fill->wide_solid;
        } else if (fill->kind == nv::host::BackgroundFill::Kind::Solid) {
          v.style.background_rgba = fill->solid_rgba;
        } else {
          v.style.background_gradient = std::move(*fill);
        }
      }
    }
  }
  if (v.style.font_family_res != 0u && v.style.font_family.empty()) {
    if (auto decoded = nv::host::decode_text_res(
            fetch_span(v.style.font_family_res, nv::host::kTextResKind.value))) {
      v.style.font_family.assign(*decoded);
    }
  }
  if (v.style.font_variations_res != 0u) {
    if (auto decoded = nv::host::decode_font_settings(
            fetch_span(v.style.font_variations_res, nv::host::kFontVariationsKind.value))) {
      v.style.font_variations = std::move(*decoded);
    }
  }
  if (v.style.font_features_res != 0u) {
    if (auto decoded = nv::host::decode_font_settings(
            fetch_span(v.style.font_features_res, nv::host::kFontFeaturesKind.value), true)) {
      v.style.font_features = std::move(*decoded);
    }
  }
  if (para != nullptr && para->runs != nullptr && para->run_count > 0u) {
    const auto resolved = nv::host::resolve_paragraph_font_settings(
        *para, [&](uint32_t res_id, nv::host::Key64 kind) { return fetch_span(res_id, kind.value); });
    if (!resolved.settings.empty() || !resolved.families.empty()) {
      v.attributed_text = attributed_string_for_paragraph(resolved.view);
    }
  }
}

}  // namespace

void resolve_node_style_resources(NodeView &v,
                                  ResourceSpanProvider resources,
                                  const NvTextParagraphView *_Nullable para) {
  if (!resources) return;
  resolve_node_style_resources_impl(
      v,
      [&](uint32_t res_id, std::span<const uint8_t> &out, NSData *__strong _Nullable &owner) {
        owner = nil;
        if (res_id == 0u) return;
        const auto bytes = resources(res_id, nv::host::kBoxShapeKind.value);
        if (nv::host::box_shape_active(bytes)) out = bytes;  // skip `BoxShape::None`, 0 copies
      },
      [&](uint32_t res_id, std::span<const uint8_t> &out, NSData *__strong _Nullable &owner) {
        owner = nil;
        if (res_id == 0u) return;
        const auto bytes = resources(res_id, nv::host::kMaskImageKind.value);
        if (!bytes.empty()) out = bytes;
      },
      [&](uint32_t res_id, uint64_t kind) -> std::span<const uint8_t> {
        return res_id != 0u ? resources(res_id, kind) : std::span<const uint8_t>{};
      },
      para);
}

void resolve_node_style_resources(NodeView &v,
                                  NSData *_Nullable (^_Nullable resources)(uint32_t resourceId, uint64_t kind),
                                  const NvTextParagraphView *_Nullable para) {
  if (resources == nil) return;
  resolve_node_style_resources_impl(
      v,
      [&](uint32_t res_id, std::span<const uint8_t> &out, NSData *__strong _Nullable &owner) {
        owner = nil;
        if (res_id == 0u) return;
        NSData *data = resources(res_id, nv::host::kBoxShapeKind.value);
        if (data == nil || data.length == 0u) return;
        const std::span<const uint8_t> bytes(static_cast<const uint8_t *>(data.bytes), data.length);
        if (nv::host::box_shape_active(bytes)) {
          owner = data;
          out = bytes;
        }
      },
      [&](uint32_t res_id, std::span<const uint8_t> &out, NSData *__strong _Nullable &owner) {
        owner = nil;
        if (res_id == 0u) return;
        NSData *data = resources(res_id, nv::host::kMaskImageKind.value);
        if (data == nil || data.length == 0u) return;
        owner = data;
        out = std::span<const uint8_t>(static_cast<const uint8_t *>(data.bytes), data.length);
      },
      [&](uint32_t res_id, uint64_t kind) -> std::span<const uint8_t> {
        NSData *data = res_id != 0u ? resources(res_id, kind) : nil;
        if (data == nil || data.length == 0u) return {};
        return std::span<const uint8_t>(static_cast<const uint8_t *>(data.bytes), data.length);
      },
      para);
}

}  // namespace nv::apple

@interface NvWeakLogicalParentRef : NSObject {
 @public
  __weak NvPlatformView *parent;
}
@end
@implementation NvWeakLogicalParentRef
@end

namespace nv::apple {
namespace {

char kNvLiveStateKey = 0;
char kNvA11yHiddenKey = 0;
char kNvLogicalParentViewKey = 0;
std::atomic<void (*)(const char *, bool)> g_live_observer{nullptr};

bool has_hidden_view_ancestor(NvPlatformView *view) {
  int depth = 0;
  for (NvPlatformView *p = view; p != nil && depth < 512; ++depth) {
    if (p.hidden || objc_getAssociatedObject(p, &kNvA11yHiddenKey) != nil) return true;
    if ([p isKindOfClass:[NvAppleContainerView class]] && ((NvAppleContainerView *)p).nvVisibilityHidden) return true;
#if !TARGET_OS_OSX
    if (p.accessibilityElementsHidden) return true;
#endif
    NvPlatformView *next = logical_parent_view(p) ?: p.superview;
    if (next == p) break;
    p = next;
  }
  return false;
}

}  // namespace

void set_logical_parent_view(NvPlatformView *_Nullable view, NvPlatformView *_Nullable logicalParent) {
  if (view == nil) return;
  if (logicalParent == nil) {
    if (objc_getAssociatedObject(view, &kNvLogicalParentViewKey) != nil) {
      objc_setAssociatedObject(view, &kNvLogicalParentViewKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    return;
  }
  NvWeakLogicalParentRef *ref =
      static_cast<NvWeakLogicalParentRef *>(objc_getAssociatedObject(view, &kNvLogicalParentViewKey));
  if (ref == nil) {
    ref = [[NvWeakLogicalParentRef alloc] init];
    objc_setAssociatedObject(view, &kNvLogicalParentViewKey, ref, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  ref->parent = logicalParent;
}

NvPlatformView *_Nullable logical_parent_view(NvPlatformView *_Nullable view) {
  if (view == nil) return nil;
  NvWeakLogicalParentRef *ref =
      static_cast<NvWeakLogicalParentRef *>(objc_getAssociatedObject(view, &kNvLogicalParentViewKey));
  return ref != nil ? ref->parent : nil;
}

void set_live_announcement_observer(void (*_Nullable observer)(const char *_Nonnull message, bool assertive)) {
  g_live_observer.store(observer, std::memory_order_release);
}

void reset_live_announcement_tracking(NvPlatformView *_Nullable view) {
  if (view == nil) return;
  objc_setAssociatedObject(view, &kNvLiveStateKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  objc_setAssociatedObject(view, &kNvA11yHiddenKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  objc_setAssociatedObject(view, &kNvLogicalParentViewKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

void update_live_region_announcement(NvPlatformView *_Nullable view, const NodeSemantics &sem) {
  if (view == nil) return;
  if (sem.hidden) {
    if (objc_getAssociatedObject(view, &kNvA11yHiddenKey) == nil) {
      objc_setAssociatedObject(view, &kNvA11yHiddenKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
  } else if (objc_getAssociatedObject(view, &kNvA11yHiddenKey) != nil) {
    objc_setAssociatedObject(view, &kNvA11yHiddenKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  }
  if (sem.hidden || !sem.live.has_value() || *sem.live == NV_ARIA_LIVE_OFF || has_hidden_view_ancestor(view)) {
    if (objc_getAssociatedObject(view, &kNvLiveStateKey) != nil) {
      objc_setAssociatedObject(view, &kNvLiveStateKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    return;
  }
  const std::string &msg = !sem.label.empty() ? sem.label : sem.value;
  if (msg.empty()) {
    objc_setAssociatedObject(view, &kNvLiveStateKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return;
  }
  NSString *nsMsg = nsstring_or_nil_from_utf8(msg);
  if (nsMsg == nil) return;
  const uint8_t mode = *sem.live;
  NSArray *prev = objc_getAssociatedObject(view, &kNvLiveStateKey);
  if (prev.count == 2u && [(NSNumber *)prev[0] unsignedCharValue] == mode && [(NSString *)prev[1] isEqualToString:nsMsg]) {
    return;
  }
  objc_setAssociatedObject(view, &kNvLiveStateKey, @[ @(mode), nsMsg ], OBJC_ASSOCIATION_RETAIN_NONATOMIC);
  const bool assertive = mode == NV_ARIA_LIVE_ASSERTIVE;
  if (auto *obs = g_live_observer.load(std::memory_order_acquire); obs != nullptr) obs(msg.c_str(), assertive);
#if TARGET_OS_OSX
  if (NSApp != nil) {
    NSAccessibilityPostNotificationWithUserInfo(NSApp, NSAccessibilityAnnouncementRequestedNotification, @{
      NSAccessibilityAnnouncementKey : nsMsg,
      NSAccessibilityPriorityKey : @(assertive ? NSAccessibilityPriorityHigh : NSAccessibilityPriorityMedium),
    });
  }
#else
  if (@available(iOS 17.0, tvOS 17.0, *)) {
    NSAttributedString *attr = [[NSAttributedString alloc]
        initWithString:nsMsg
            attributes:@{UIAccessibilitySpeechAttributeQueueAnnouncement : @(assertive ? NO : YES)}];
    UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, attr);
  } else {
    UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, nsMsg);
  }
#endif
}

}  // namespace nv::apple
