#pragma once

#include <nv/gtk/host.hpp>

#include <nv/host/ascii.hpp>
#include <nv/host/filter_stages.hpp>
#include <nv/host/text_lines.hpp>

#include <algorithm>
#include <cmath>
#include <string>
#include <string_view>
#include <vector>

#ifndef NV_GTK_CHECK_VERSION
#define NV_GTK_CHECK_VERSION(maj, min, mic) GTK_CHECK_VERSION(maj, min, mic)
#endif

namespace nv::gtk {

/// `g_object_get_data` key of the `GtkNodeView` behind each retained widget.
inline constexpr const char* kViewKey = "nv-gtk-view";
/// The node whose text a label child of its own box shows.
inline constexpr const char* kOwnLabelKey = "nv-gtk-own-label";
/// `g_object_get_data` key of the scroll view owning a `GtkFixed` scroll content.
inline constexpr const char* kScrollOwnerKey = "nv-gtk-scroll-owner";

/// One pooled backdrop scrim of the top layer (behind a modal / `BACKDROP_SCRIM` overlay): blocks
/// pointer and wheel input below it and paints `color` when `paint`.
struct GtkScrimSlot {
  GtkWidget* widget = nullptr;  // owned (ref-sunk) `GtkDrawingArea`
  GtkEventController* scroll = nullptr;
  host::ScrimColor color;
  bool paint = false;
};

/// Widget family realized for a node; part of the `RetainedTree` tag, so a change recreates it.
enum class WidgetKind : uint32_t { Fixed, Label, Scrolled, NativeComponent };

/// One retained GTK view: its widget plus every signal binding it owns (no side tables).
/// The lines of bytes `start..end` of a label, `shift` points above its baseline.
/// `bg_rgba` holds an inline run's opaque background when it must paint before behind-glyph lines
/// (background -> underline/overline -> glyphs -> line-through).
struct GtkTextLines {
  int start = 0;
  int end = 0;
  float shift = 0.0f;
  uint32_t bg_rgba = 0u;
  host::TextLines lines;
  friend bool operator==(const GtkTextLines&, const GtkTextLines&) noexcept = default;
};

/// One cached Pango visual X interval for `text_lines[run_index]`, relative to the label's bounds origin.
struct GtkCachedLineSpan {
  uint32_t run_index = 0u;
  double x0 = 0.0, x1 = 0.0;
  double line_top = 0.0, line_h = 0.0, baseline = 0.0;
  float top_rel = 0.0f;
};

struct GtkNodeView {
  NvGtkHost* host = nullptr;
  uint32_t id = 0u;  // packed `NodeId`
  WidgetKind kind = WidgetKind::Fixed;
  GtkWidget* widget = nullptr;   // owned (ref-sunk)
  GtkWidget* content = nullptr;  // where children are placed (`GtkFixed`), null for leaves
  NvLayoutRect local{};
  NvLayoutRect promoted_local{};  // host-relative box when `stacking_host_id != 0`
  host::Transform2D transform{};  // `nv.transform`, painted by `placement` about the local box
  host::StickyConstraint sticky{};
  float sticky_dx = 0.0f, sticky_dy = 0.0f, rtl_origin_shift = 0.0f;
  int64_t paint_rank = 0; int32_t layout_order = 0; uint32_t sibling_order = 0u, stacking_host_id = 0u, scene_parent_id = 0u;
  uint8_t stacking_barrier_bits = 0u; bool is_rtl = false, ordered_container = false, ordered_container_known = false;
  [[nodiscard]] const NvLayoutRect& effective_local() const noexcept { return stacking_host_id != 0u ? promoted_local : local; }
  NvLayoutRect content_box{};  // content rect relative to GTK inner-border box (snapshot origin)
  host::ResolvedBoxBorders resolved_borders{};
  std::optional<host::BoxBorders> box_borders;
  uint32_t border_color = 0u;
  float border_radius = 0.0f;
  uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
  uint8_t outline_style = NV_BORDER_STYLE_SOLID;
  [[nodiscard]] float css_border_side(size_t i) const noexcept {
    return (resolved_borders.has_visible_border() && resolved_borders.side_present(i)) ? resolved_borders.sides[i].width
                                                                                       : 0.0f;
  }
  std::vector<uint8_t> clip_path_bytes;  // `Visual::clip_path` (`nv.res.box_shape`)
  host::FilterStages filter;               // `Visual::filter` lowered stages
  host::FilterStages backdrop_filter;      // `Visual::backdrop_filter` lowered stages
  uint8_t mix_blend_mode = NV_BLEND_MODE_NORMAL;
  std::vector<uint8_t> mask_image_bytes;   // `Visual::mask_image` (`nv.res.mask_image`)
  std::vector<uint8_t> border_shape_bytes;
  std::vector<host::BoxShadow> box_shadows;  // decoded `Visual::box_shadows` (CSS or shape paint)
  uint32_t background_rgba = 0u;
  std::optional<host::BackgroundFill> background_fill;
  std::vector<host::FontSetting> font_variations;
  std::vector<host::FontSetting> font_features;
  uint32_t applied_clip_path_res = 0u;
  uint32_t applied_border_shape_res = 0u;
  uint32_t applied_filter_res = 0u;
  uint32_t applied_backdrop_filter_res = 0u;
  uint32_t applied_mask_image_res = 0u;
  uint32_t applied_background_fill_res = 0u;
  uint32_t applied_box_shadows_res = 0u;
  uint32_t applied_box_borders_res = 0u;
  uint32_t applied_font_variations_res = 0u;
  uint32_t applied_font_features_res = 0u;
  uint32_t outline_color = 0u;
  float outline_width = 0.0f;
  float outline_offset = 0.0f;
  bool clips_overflow = false;
  /// Lines of text that Pango and GTK CSS cannot draw, split behind/over the label's glyphs.
  std::vector<GtkTextLines> text_lines;
  mutable PangoLayout* cached_lines_layout = nullptr;
  mutable guint cached_lines_serial = 0u;
  mutable int cached_lines_width = -2;
  mutable int cached_lines_lo_x = 0, cached_lines_lo_y = 0;
  mutable std::vector<GtkCachedLineSpan> cached_line_spans;
  GtkNodeSemantics sem;

  // Press / keyboard & focus / drag-and-drop.
  GtkGesture* click = nullptr;
  GtkDropTarget* drop_target = nullptr;
  uint32_t drag_events = 0u;
  uint8_t drag_accept = 0u;
  uint8_t drop_effect = 0u;
  uint32_t drag_session_id = 0u;
  bool wants_press = false;
  bool wants_key_down = false;
  bool wants_key_up = false;
  bool wants_paste = false;
  bool focusable = false;
  bool captures_text_keys = false;
  bool inert = false;  // an overlay root below the topmost modal (`NvGtkHost::set_overlay_inert`)
  std::optional<int16_t> tab_index;
  std::string dom_id;
  uint32_t aria_relations_res = 0u;
  std::unordered_map<int, std::vector<GtkWidget*>> applied_relations;

  // Scroll.
  GtkWidget* fade_bin = nullptr;
  // Owned paragraph `GtkLabel` when a `WidgetKind::Fixed` paragraph root hosts inline widget boxes.
  GtkWidget* own_label = nullptr;
  gulong h_handler = 0u;
  gulong h_changed_handler = 0u;
  gulong v_handler = 0u;
  GtkEventController* scroll_ctrl = nullptr;
  uint32_t last_requested_seq = 0u;
  uint8_t scroll_axes = NV_SCROLL_AXES_VERTICAL;
  uint8_t overscroll_behavior_x = NV_OVERSCROLL_BEHAVIOR_AUTO;
  uint8_t overscroll_behavior_y = NV_OVERSCROLL_BEHAVIOR_AUTO;
  float fading_edge_length = 0.0f;
  float pending_requested_x = NAN;
  float pending_requested_y = NAN;
  double logical_scroll_x = 0.0, last_hadj_max = -1.0;
  bool request_pending = false;
  bool scrolling_programmatically = false;
  bool scroll_paging = false;
  uint8_t scroll_snap_axis = NV_SCROLL_SNAP_AXIS_NONE;
  bool wants_scroll_snap = false;
  [[nodiscard]] bool has_scroll_snap() const noexcept {
    return scroll_paging || scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  }
  bool wants_scroll_prepare = false;
  guint scroll_settle_source = 0u;

  // Focus controller and sync state.
  GtkEventController* focus = nullptr;
  bool synced = false;

  // Zero-overhead component dispatch state (updated on dirty sync, read in 1 branch on snapshot).
  uint8_t primary_slot = NV_PRIMARY_SLOT_NONE;
  host::SlotMask128 active_paint{};
  bool extents_dirty = false;  // queued in `NvGtkHost::dirty_scroll_extents_`
  uint64_t redraw_count = 0u;

  [[nodiscard]] float content_width() const noexcept;
  [[nodiscard]] float content_height() const noexcept;
};

namespace gtk_internal {

/// Line bits of `run` that Pango cannot draw (dotted/dashed styles, overlines, and any bit claimed
/// by color, thickness, or underline offset via `TextLines::custom_lines()`).
[[nodiscard]] inline uint8_t custom_lines_for(const NvTextRun& run) noexcept {
  if (run.text_decoration == 0u) return 0u;
  if (run.text_decoration_style == NV_TEXT_DECORATION_STYLE_DOTTED ||
      run.text_decoration_style == NV_TEXT_DECORATION_STYLE_DASHED) {
    return run.text_decoration;
  }
  return static_cast<uint8_t>(host::TextLines::of(run).custom_lines() |
                              (run.text_decoration & NV_TEXT_DECORATION_OVERLINE));
}
/// The lines of `node`'s text that `ClipFade.cpp` paints around its label.
[[nodiscard]] std::vector<GtkTextLines> text_lines_over(const host::NodeData& node, bool own_label = false);
[[nodiscard]] uint64_t text_lines_pango_range_calls() noexcept;
void reset_text_lines_pango_range_calls() noexcept;

/// Packed RGBA8888 (`r | g << 8 | b << 16 | a << 24`) as straight float channels.
[[nodiscard]] inline GdkRGBA gdk_rgba(uint32_t rgba) noexcept {
  const auto channel = [rgba](uint32_t shift) { return static_cast<float>((rgba >> shift) & 0xFFu) / 255.0f; };
  return GdkRGBA{channel(0u), channel(8u), channel(16u), channel(24u)};
}
/// Sets Cairo's source color from packed RGBA8888 (`r | g << 8 | b << 16 | a << 24`).
inline void set_cairo_rgba(cairo_t* cr, uint32_t rgba) noexcept {
  const GdkRGBA c = gdk_rgba(rgba);
  cairo_set_source_rgba(cr, c.red, c.green, c.blue, c.alpha);
}
/// Appends a resolved `nv.res.box_shape` path onto `cr` inside `box` with `inset_px` (`Borders.cpp`).
bool append_box_shape_cairo(cairo_t* cr, std::span<const uint8_t> bytes, const graphene_rect_t& box, float inset_px);
/// Appends a G2 continuous squircle path onto `cr` (`Borders.cpp`).
bool append_squircle_cairo(cairo_t* cr, float x, float y, float w, float h, float radius);
#if NV_GTK_CHECK_VERSION(4, 14, 0)
[[nodiscard]] GskPath* build_box_shape_gsk_path(std::span<const uint8_t> bytes, float ox, float oy, float fw, float fh,
                                                float inset_px);
[[nodiscard]] GskPath* build_squircle_gsk_path(float ox, float oy, float fw, float fh, float radius);
#endif

using host::positive_or;

struct MappedKey {
  std::string key;
  std::string code;
  uint32_t flags = 0u;
  uint32_t key_code = 0u;
};

/// Core widget kind for `node` (`realizing_paint` forces `WidgetKind::Fixed` so `PaintComponent`
/// draws inside `GtkWidgetClass::snapshot` with zero extra widgets).
[[nodiscard]] WidgetKind widget_kind(const host::NodeData& node, bool realizing_paint = false) noexcept;
/// Construct-only in GTK4: part of the view tag, so a role change recreates the widget.
[[nodiscard]] GtkAccessibleRole accessible_role(const host::NodeData& node) noexcept;
[[nodiscard]] GtkNodeSemantics node_semantics(const host::NodeData& node,
                                              std::optional<host::AriaRelations> relations = std::nullopt);
void apply_accessibility(GtkWidget* widget, const GtkNodeSemantics& sem);
void set_accessible_relation(GtkAccessible* acc, GtkAccessibleRelation rel, const std::vector<GtkWidget*>& targets);
/// `NV_EVENT_FLAG_MOD_*` bits of GDK modifier `state`.
[[nodiscard]] uint32_t gdk_modifier_flags(GdkModifierType state) noexcept;
[[nodiscard]] MappedKey map_gdk_key(guint keyval, guint keycode, GdkModifierType state);
/// `text_inset`: the widget lays its own text out (`GtkEditable`), so its CSS padding is the
/// node's content inset (border + layout padding), as a web `<input>` insets its text.
void build_css_rule_into(std::string& out, std::string_view selector, const host::NodeData& node,
                         WidgetKind kind, std::span<const host::BoxShadow> shadows,
                         const host::ResolvedBoxBorders& borders,
                         const std::optional<host::BackgroundFill>& bg_fill = std::nullopt,
                         std::span<const host::FontSetting> font_variations = {},
                         std::span<const host::FontSetting> font_features = {},
                         bool has_border_shape = false, bool text_inset = false,
                         bool defer_label_bg = false);
[[nodiscard]] std::string css_rgba(uint32_t rgba);
[[nodiscard]] std::string css_background_fill(const std::optional<host::BackgroundFill>& fill, uint32_t fallback_rgba);
/// An authored `font-family` list made safe for a CSS string and Pango (control bytes, quotes,
/// and CSS block punctuation dropped; bounded length). The painter's CSS and the measurer's
/// Pango description use the same string, so both resolve the same font.
[[nodiscard]] std::string font_family_list(std::string_view authored);
/// The same list as a CSS `font-family` value: each family a quoted CSS string, unquoted
/// generics (`monospace`, ASCII case-insensitive) as keywords.
[[nodiscard]] std::string font_family_css(std::string_view authored);
/// Pango's wrap mode for a resolved `TextWrap` (`None` keeps Pango's default; callers unset the width).
[[nodiscard]] PangoWrapMode pango_wrap(host::TextWrap wrap) noexcept;
[[nodiscard]] std::string css_float(double value);
[[nodiscard]] const char* cursor_name(uint8_t cursor) noexcept;
void load_css(GtkCssProvider* provider, const std::string& css);
void detach_from_parent(GtkWidget* widget);
void unparent_children(GtkWidget* container);
/// True when `widget` is an `NvGtkPaintFixed` container (derived directly from `GtkWidget`).
[[nodiscard]] bool is_paint_fixed(GtkWidget* widget) noexcept;
/// Creates a single-child scroll fade bin bound to `view` (ClipFade.cpp).
[[nodiscard]] GtkWidget* new_fade_bin(GtkNodeView* view);
void detach_fade_bin(GtkWidget* bin) noexcept;
/// Creates a `GtkFixed` subclass that applies child `clip-path` and squircle masks in `snapshot`.
[[nodiscard]] GtkWidget* new_mask_fixed();
/// Snapshots `child` under `parent`, pushing `clip-path` / continuous squircle masks around the
/// full child render tree (CSS background, border, content, and descendants).
void snapshot_masked_child(GtkWidget* parent, GtkWidget* child, GtkSnapshot* snapshot);
/// Returns `true` when `stages` contains morphology, directional blur, or spread drop shadow.
[[nodiscard]] bool filter_stages_need_cpu(const host::FilterStages& stages) noexcept;
/// Renders `node` through `stages` on a Cairo ARGB32 surface and appends the resulting texture.
void append_filtered_render_node_cpu(GtkSnapshot* snapshot, GskRenderNode* node,
                                     const graphene_rect_t& bounds, const host::FilterStages& stages,
                                     bool clamp_edges, double scale_factor = 1.0);
/// Paints `v`'s `border_shape`-clipped background (Solid/WideSolid/Linear/Elliptical Radial/Conic) (`ClipFade.cpp`).
void paint_box_shape_background(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
void paint_box_shape_borders_and_rings(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
/// Paints outer (`inset == false`) or inset shadows along `v.border_shape_bytes` (`Borders.cpp`).
void paint_box_shape_shadows(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& box, float bw,
                             bool inset);
/// Cairo-only shaped-shadow path used on GTK < 4.10 (no `gtk_snapshot_push_mask`) and directly unit-tested.
void paint_box_shape_shadows_cairo(GtkSnapshot* snapshot, std::span<const uint8_t> shape_bytes,
                                   std::span<const host::BoxShadow> shadows, const graphene_rect_t& box,
                                   float bw, bool inset);
void paint_squircle_borders(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
void paint_squircle_ring(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
void paint_squircle_outline(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
void append_background_fill(GtkSnapshot* snapshot, const graphene_rect_t& bounds,
                            const std::optional<host::BackgroundFill>& bg_fill, uint32_t fallback_rgba);
/// Paints circular rounded-rect borders with custom dash, flat-clip, or stripe via Cairo (`Borders.cpp`).
void paint_rrect_borders(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
/// Paints `EdgeStripe` flush inside the padding-box contour above background and below borders (`Borders.cpp`).
void paint_edge_stripe(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds);
/// Pushes an alpha mask for `nv.res.box_shape` (per-corner radii, squircle/scoop/notch/bevel) onto `snapshot`.
void push_box_shape_clip_mask(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& box,
                              float inset_px, int& pushed);
/// Pushes a continuous-squircle alpha mask for uniform `radius` onto `snapshot` (GTK 4.14+; rounded clip fallback).
void push_squircle_clip_mask(GtkSnapshot* snapshot, const graphene_rect_t& box, float radius, int& pushed);
/// Stores the root widget's `BackgroundFill` + fallback RGBA for `paint_parent_blend_backdrop`.
void set_root_blend_backdrop(GtkWidget* root, uint32_t bg_rgba, const std::optional<host::BackgroundFill>& bg_fill);
/// Snapshots every child of `parent`, pushing `gtk_snapshot_push_blend` for any blended child
/// with `parent`'s own background painted inside the bottom layer so the first blended child
/// composites against its parent's background rather than an empty transparent surface.
void snapshot_children_with_blend(GtkWidget* parent, GtkSnapshot* snapshot);
/// Syncs the `.nv-blend-host` CSS class on `container` when any direct child uses `mix-blend-mode`.
void sync_blend_host_class(GtkWidget* container);
/// Pushes `gtk_snapshot_push_mask` (`ALPHA`, `LUMINANCE`, or `INVERTED_ALPHA` for `Cutout`)
/// for `nv.res.mask_image` (`BlendMask.cpp`); returns the number of snapshot nodes to pop.
int push_mask_image(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& bounds);
/// Updates `v`'s `mix_blend_mode` and `mask_image_bytes`; returns `true` when snapshot redraw is needed.
bool update_blend_mask_state(GtkNodeView& v, uint8_t blend_mode, uint32_t mask_res,
                             bool unchanged, std::span<const uint8_t> raw_bytes);
/// Returns `true` when `(x, y)` in `widget`-local coordinates passes `v` and all ancestor clip-paths.
[[nodiscard]] bool view_contains_point(const GtkNodeView* v, GtkWidget* widget, double x, double y) noexcept;
/// Disconnects every handler bound to `v` before dropping the widget's controller.
void remove_controller(GtkNodeView& v, GtkEventController* controller);
void on_focus_enter(GtkEventControllerFocus*, gpointer data);
void on_focus_leave(GtkEventControllerFocus*, gpointer data);
/// Cancels any pending scroll-paging settle timer on `v`.
void cancel_scroll_settle(GtkNodeView& v) noexcept;
[[nodiscard]] inline double hadj_core_to_native(double logical_x, double max_x, bool is_rtl) noexcept {
  const double m = std::max(0.0, max_x);
  return std::clamp(is_rtl ? (m + logical_x) : logical_x, 0.0, m);
}
[[nodiscard]] inline double hadj_native_to_core(double native_x, double max_x, bool is_rtl) noexcept {
  const double m = std::max(0.0, max_x);
  return is_rtl ? std::clamp(native_x - m, -m, 0.0) : std::clamp(native_x, 0.0, m);
}
/// Reconciles `hadj` from authoritative `v.logical_scroll_x` whenever native `max = upper - page_size` changes
/// (both LTR and RTL).
inline bool reconcile_hadj(GtkNodeView& v, GtkAdjustment* hadj) noexcept {
  if (hadj == nullptr) return false;
  const double cur_max = std::max(0.0, gtk_adjustment_get_upper(hadj) - gtk_adjustment_get_page_size(hadj));
  if (v.last_hadj_max >= 0.0 && std::abs(cur_max - v.last_hadj_max) <= 1e-6) return false;
  v.last_hadj_max = cur_max;
  const double want = hadj_core_to_native(v.logical_scroll_x, cur_max, v.is_rtl);
  if (std::abs(gtk_adjustment_get_value(hadj) - want) > 1e-6) {
    host::ScopedBoolFlag guard(v.scrolling_programmatically);
    gtk_adjustment_set_value(hadj, want);
  }
  return true;
}
/// Resolves the logical horizontal X to dispatch on a user `value-changed` signal (`false`: suppress echo/range-clamp).
inline bool resolve_user_scroll_x(GtkNodeView& v, GtkAdjustment* adj, GtkAdjustment* ha, float& out_x) noexcept {
  if (adj != ha || ha == nullptr) {
    out_x = static_cast<float>(v.logical_scroll_x);
    return true;
  }
  if (reconcile_hadj(v, ha)) return false;
  const double cur_max = std::max(0.0, gtk_adjustment_get_upper(ha) - gtk_adjustment_get_page_size(ha));
  const double cur_phys = gtk_adjustment_get_value(ha);
  if (std::abs(cur_phys - hadj_core_to_native(v.logical_scroll_x, cur_max, v.is_rtl)) <= 1e-6) return false;
  v.logical_scroll_x = hadj_native_to_core(cur_phys, cur_max, v.is_rtl);
  v.last_hadj_max = cur_max;
  out_x = static_cast<float>(v.logical_scroll_x);
  return true;
}
inline void apply_rtl_direction_flip(GtkNodeView& v) noexcept {
  v.logical_scroll_x = v.is_rtl ? std::min(0.0, v.logical_scroll_x) : std::max(0.0, v.logical_scroll_x);
  if (GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(v.widget))) {
    const double max_x = std::max(0.0, gtk_adjustment_get_upper(hadj) - gtk_adjustment_get_page_size(hadj));
    v.last_hadj_max = max_x;
    const double want = hadj_core_to_native(v.logical_scroll_x, max_x, v.is_rtl);
    host::ScopedBoolFlag guard(v.scrolling_programmatically);
    gtk_adjustment_set_value(hadj, want);
  }
}
/// The `GtkNodeView` behind `widget` or its nearest ancestor (`nullptr` above every view).
[[nodiscard]] GtkNodeView* view_at_or_above(GtkWidget* widget) noexcept;
[[nodiscard]] int px(float v) noexcept;

}  // namespace gtk_internal

/// Allocation transform placing `v` at `(x, y)` in its parent and painting its `nv.transform`:
/// pure 2D transforms stay on 2D GSK primitives (so the Cairo renderer never hits its error-pink
/// fallback), while 3D transforms use `gsk_transform_perspective`, `translate_3d`, and `rotate_3d`.
/// Owned by the caller.
inline GskTransform* placement(const GtkNodeView& v, float x, float y) {
  const host::Transform2D& tf = v.transform;
  graphene_point_t pt = GRAPHENE_POINT_INIT(x, y);
  if (!tf.has_transform_ops() && !tf.has_perspective()) return gsk_transform_translate(nullptr, &pt);
  const float w = std::max(0.0f, v.local.width), h = std::max(0.0f, v.local.height);
  if (!tf.has_3d()) {
    const float ox = tf.origin_x * w, oy = tf.origin_y * h;
    pt = GRAPHENE_POINT_INIT(x + ox + tf.translate_x, y + oy + tf.translate_y);
    GskTransform* t = gsk_transform_translate(nullptr, &pt);
    t = gsk_transform_scale(t, tf.scale_x, tf.scale_y);
    if (std::fabs(tf.rotate_deg) > 1e-6f) t = gsk_transform_rotate(t, tf.rotate_deg);
#if GTK_CHECK_VERSION(4, 6, 0)
    if (std::fabs(tf.skew_x) > 1e-6f) t = gsk_transform_skew(t, host::safe_skew_deg(tf.skew_x), 0.0f);
    if (std::fabs(tf.skew_y) > 1e-6f) t = gsk_transform_skew(t, 0.0f, host::safe_skew_deg(tf.skew_y));
#endif
    pt = GRAPHENE_POINT_INIT(-ox, -oy);
    return gsk_transform_translate(t, &pt);
  }
  const float ox = tf.origin_x * w, oy = tf.origin_y * h;
  pt = GRAPHENE_POINT_INIT(x + ox, y + oy);
  GskTransform* t = gsk_transform_translate(nullptr, &pt);
  if (tf.has_perspective() && tf.has_transform_ops()) t = gsk_transform_perspective(t, tf.perspective);
  if (std::fabs(tf.translate_x) > 1e-6f || std::fabs(tf.translate_y) > 1e-6f || std::fabs(tf.translate_z) > 1e-6f) {
    graphene_point3d_t p3 = GRAPHENE_POINT3D_INIT(tf.translate_x, tf.translate_y, tf.translate_z);
    t = gsk_transform_translate_3d(t, &p3);
  }
  if (std::fabs(tf.scale_x - 1.0f) > 1e-6f || std::fabs(tf.scale_y - 1.0f) > 1e-6f) {
    t = gsk_transform_scale(t, tf.scale_x, tf.scale_y);
  }
  if (std::fabs(tf.rotate_deg) > 1e-6f) t = gsk_transform_rotate(t, tf.rotate_deg);
  if (std::fabs(tf.rotate_x) > 1e-6f) t = gsk_transform_rotate_3d(t, tf.rotate_x, graphene_vec3_x_axis());
  if (std::fabs(tf.rotate_y) > 1e-6f) t = gsk_transform_rotate_3d(t, tf.rotate_y, graphene_vec3_y_axis());
#if GTK_CHECK_VERSION(4, 6, 0)
  if (std::fabs(tf.skew_x) > 1e-6f) t = gsk_transform_skew(t, host::safe_skew_deg(tf.skew_x), 0.0f);
  if (std::fabs(tf.skew_y) > 1e-6f) t = gsk_transform_skew(t, 0.0f, host::safe_skew_deg(tf.skew_y));
#endif
  pt = GRAPHENE_POINT_INIT(-ox, -oy);
  return gsk_transform_translate(t, &pt);
}

/// Returns `true` when `v` has `backface-visibility: hidden` and its accumulated 3D matrix faces
/// away from the viewer.
inline bool is_backface_culled(const GtkNodeView& v) noexcept {
  if (!v.transform.is_backface_hidden()) return false;
  const GtkNodeView* chain[16];
  int n = 0;
  for (GtkWidget* w = v.widget; w != nullptr && n < 16; w = gtk_widget_get_parent(w)) {
    if (const GtkNodeView* nv = gtk_internal::view_at_or_above(w)) {
      if (n == 0 || chain[n - 1] != nv) chain[n++] = nv;
      w = nv->widget;
    }
  }
  host::Mat4 mat = host::Mat4::identity();
  for (int i = n - 1; i >= 0; --i) {
    const GtkNodeView* cur = chain[i];
    if (cur->transform.has_transform_ops()) {
      mat = mat * cur->transform.surface_matrix_3d(cur->local.x, cur->local.y, cur->local.width, cur->local.height);
    }
    if (i > 0) {
      if (!cur->transform.is_preserve_3d()) mat = mat.flatten_z();
      host::Mat4 p{};
      if (cur->transform.child_perspective_matrix(cur->local.x, cur->local.y, cur->local.width, cur->local.height, p)) {
        mat = mat * p;
      }
    }
  }
  return mat.is_backface(v.local.x + v.local.width * 0.5f, v.local.y + v.local.height * 0.5f);
}

/// Places `v` at `(x, y)` in `GtkFixed` `parent` with its `nv.transform` (re-inserting a child
/// resets its position, so callers re-apply after `gtk_widget_insert_after`).
inline void place_in_fixed(GtkWidget* parent, const GtkNodeView& v, float x, float y) {
  if (const auto* sc = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(parent), kScrollOwnerKey))) {
    x += sc->rtl_origin_shift;
  }
  GskTransform* t = placement(v, x, y);
  gtk_fixed_set_child_transform(GTK_FIXED(parent), v.widget, t);
  gsk_transform_unref(t);
  const bool culled = is_backface_culled(v);
  gtk_widget_set_child_visible(v.widget, !culled);
  gtk_widget_set_can_target(v.widget, !culled);
}

/// Puts `v` where its layout and its sticky offset want it inside of `parent`.
inline void place_or_allocate(GtkWidget* parent, const GtkNodeView& v) {
  const NvLayoutRect& loc = v.effective_local();
  if (GTK_IS_FIXED(parent)) place_in_fixed(parent, v, loc.x + v.sticky_dx, loc.y + v.sticky_dy);
  else gtk_widget_queue_allocate(parent);
}

}  // namespace nv::gtk
