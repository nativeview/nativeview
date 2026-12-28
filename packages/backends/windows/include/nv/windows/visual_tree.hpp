// Portable retained model of one Windows host surface: `RetainedTree` mirrors the runtime scene
// (O(changed)) into owned `WinNodeVisual`s that the Direct2D painter, hit testing, and the native
// `EDIT` overlays read after the scene guard is released. Platform independent (built and tested on
// every OS); only painting and overlays are Win32. Floats arrive sealed by `read_node` /
// `assign_box_shadows`; nothing here re-validates them.
#pragma once

#include <nv/windows/component.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/detail/dispatch.hpp>
#include <nv/host/filter_stages.hpp>
#include <nv/generated/nv_mask_image.generated.hpp>
#include <nv/host/retained_tree.hpp>
#include <nv/host/stacking.hpp>
#include <nv/host/sticky.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/text_selection.hpp>
#include <nv/host/scrollbar.hpp>
#include <nv/host/top_layer_scene.hpp>

#include <algorithm>
#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::win {

/// Axis-aligned rectangle in surface DIPs.
struct Rect {
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;

  [[nodiscard]] float right() const noexcept { return x + width; }
  [[nodiscard]] float bottom() const noexcept { return y + height; }
  [[nodiscard]] bool empty() const noexcept { return !(width > 0.0f && height > 0.0f); }
  [[nodiscard]] NvLayoutRect layout() const noexcept { return NvLayoutRect{x, y, width, height}; }
  [[nodiscard]] static Rect of(const NvLayoutRect& r) noexcept { return {r.x, r.y, r.width, r.height}; }
  [[nodiscard]] static Rect of(const NvOverlayItem& ov) noexcept { return {ov.x, ov.y, ov.width, ov.height}; }
  [[nodiscard]] bool contains(float px, float py) const noexcept {
    return !empty() && px >= x && px <= right() && py >= y && py <= bottom();
  }
  [[nodiscard]] bool intersects(const Rect& o) const noexcept {
    return !empty() && !o.empty() && x < o.right() && o.x < right() && y < o.bottom() && o.y < bottom();
  }
  [[nodiscard]] Rect intersect(const Rect& o) const noexcept {
    const float l = std::max(x, o.x), t = std::max(y, o.y);
    return Rect{l, t, std::max(0.0f, std::min(right(), o.right()) - l), std::max(0.0f, std::min(bottom(), o.bottom()) - t)};
  }
  /// Smallest rect covering both (an empty side contributes nothing).
  [[nodiscard]] Rect unite(const Rect& o) const noexcept {
    if (o.empty()) return *this;
    if (empty()) return o;
    const float l = std::min(x, o.x), t = std::min(y, o.y);
    return Rect{l, t, std::max(right(), o.right()) - l, std::max(bottom(), o.bottom()) - t};
  }
  [[nodiscard]] Rect inflate(float d) const noexcept { return Rect{x - d, y - d, width + 2.0f * d, height + 2.0f * d}; }
  friend bool operator==(const Rect&, const Rect&) noexcept = default;
};

/// Resolved (inherited) typography with an owned font family.
struct TextPaint {
  uint32_t color = 0xFF000000u;
  float font_size = 16.0f;
  host::LengthValue line_height{NV_LENGTH_AUTO, 0.0f};
  float letter_spacing = 0.0f;
  std::string font_family;  // empty: platform UI font
  uint32_t max_lines = 0u;
  uint16_t font_weight = 400u;
  uint8_t font_style = NV_FONT_STYLE_NORMAL;
  uint8_t white_space = NV_WHITE_SPACE_NORMAL;
  uint8_t word_break = NV_WORD_BREAK_NORMAL;
  uint8_t overflow_wrap = NV_OVERFLOW_WRAP_NORMAL;
  uint8_t text_align = NV_TEXT_ALIGN_START;
  uint8_t text_decoration = 0u;
  uint8_t text_decoration_style = NV_TEXT_DECORATION_STYLE_SOLID;
  uint8_t user_select = NV_USER_SELECT_AUTO;
  std::vector<host::FontSetting> font_variations;
  std::vector<host::FontSetting> font_features;  // OpenType features (`value` = feature value)

  [[nodiscard]] static TextPaint from(const host::TextStyle& s);
  /// Resolved typography from a paragraph view + primary run (no colour / alignment / decoration).
  [[nodiscard]] static TextPaint from(const NvTextParagraphView& para, const NvTextRun& run);
  [[nodiscard]] host::TextWrap wrap() const noexcept { return host::text_wrap(white_space, word_break, overflow_wrap); }
  friend bool operator==(const TextPaint&, const TextPaint&) = default;
};

/// Owned per-run style of a multi-run paragraph (copied while the scene guard is held).
struct WinTextRun {
  uint32_t text_off = 0u;
  uint32_t text_len = 0u;
  uint32_t color = 0xFF000000u;
  uint32_t background = 0u;
  float font_size = 16.0f;
  float letter_spacing = 0.0f;
  uint16_t font_weight = 400u;
  uint8_t font_style = NV_FONT_STYLE_NORMAL;
  uint8_t text_decoration = 0u;
  uint8_t text_decoration_style = NV_TEXT_DECORATION_STYLE_SOLID;
  uint8_t flags = 0u;
  std::string font_family;
  std::vector<host::FontSetting> font_variations;
  std::vector<host::FontSetting> font_features;
  float baseline_shift = 0.0f;  // DIPs, positive raises (paint only: layout ignores it)
  float line_height = 0.0f;     // Placeholder outer height when `flags & kTextRunFlagPlaceholder`
  uint8_t line_height_unit = 0u;

  friend bool operator==(const WinTextRun&, const WinTextRun&) = default;
};

/// Optional semantics layered by a `WinNativeViewComponent` plugin (reset each chrome sync).
struct WinNativeSemantics {
  bool disabled = false;
  bool busy = false;
  std::optional<uint8_t> default_role;
  std::optional<bool> focusable;
  friend bool operator==(const WinNativeSemantics&, const WinNativeSemantics&) noexcept = default;
};

/// One retained node: everything painting, hit testing, and native overlays need, owned.
struct WinNodeVisual {
  uint32_t id = 0u;      // packed `NodeId`
  uint32_t parent = 0u;  // packed `NodeId` (the root's id for top-level nodes)
  host::NodeKind kind = host::NodeKind::View;
  uint8_t primary_slot = NV_PRIMARY_SLOT_NONE;
  host::SlotMask128 active_paint{};
  WinNativeViewHandle native_view{};
  WinNativeSemantics native_semantics{};
  Rect local;    // relative to the parent's (unscrolled) origin
  host::Transform2D transform;  // `nv.transform` over `local`'s box (PaintFrame.cpp)
  Rect content;  // content box (inside border and padding), relative to `local`'s origin: text
                 // and paint components draw here
  host::VisualStyle visual;
  std::optional<host::BoxBorders> box_borders;
  host::ResolvedBoxBorders resolved_borders{};
  std::optional<host::WideColor> background_wide_color;
  std::optional<uint32_t> background_solid_override;
  std::optional<host::BackgroundFill> background_gradient;  // Linear / Radial / Conic `background_fill`
  std::vector<host::BoxShadow> shadows;
  std::vector<uint8_t> clip_path_bytes;  // `Visual::clip_path` (`nv.res.box_shape`)
  std::vector<uint8_t> border_shape_bytes;
  std::vector<uint8_t> mask_image_bytes;  // `Visual::mask_image` (`nv.res.mask_image`)
  std::vector<host::FilterStage> filter;           // `Visual::filter` lowered stages (empty: none)
  std::vector<host::FilterStage> backdrop_filter;  // `Visual::backdrop_filter` lowered stages
  float filter_outset = 0.0f;  // how far `filter` moves the node's and its subtree's paint
  float shadow_reach = 0.0f;   // how far outer shadows, outline and `filter` paint beyond the rect
  TextPaint text_style;
  std::string text;
  std::vector<WinTextRun> text_runs;  // non-empty for multi-run / richly-styled paragraphs
  std::vector<host::TextHighlightSpan> highlights;
  std::optional<host::TextHighlightSpan> live_selection;
  uint32_t selection_area_id = 0u;
  bool dark_scheme = false;
  uint32_t shadows_res = 0u;  // resource ids last decoded (re-read only when changed or republished)
  uint32_t highlights_res = 0u;
  uint32_t box_borders_res = 0u;
  uint32_t clip_path_res = 0u;
  uint32_t border_shape_res = 0u;
  uint32_t filter_res = 0u;
  uint32_t backdrop_filter_res = 0u;
  uint32_t mask_image_res = 0u;
  uint32_t background_fill_res = 0u;
  uint32_t font_variations_res = 0u;
  uint32_t font_features_res = 0u;
  uint64_t redraw_count = 0u;  // paint-component invalidation count
  host::ScrollData scroll;
  host::InteractionData interaction;
  std::optional<uint8_t> a11y_expanded;  // `NV_ARIA_TRI_STATE_*` when set on `nv.accessibility`
  uint32_t drag_events = 0u;     // `NV_DRAG_DROP_EVENT_SET_*` bits
  bool draggable = false;
  uint8_t drag_accept = 0u;   // `NV_DRAG_ACCEPT_MASK_*` bits
  uint8_t drop_effect = 0u;   // `NV_DROP_EFFECT_*`
  uint32_t layout_events = 0u;  // `NV_LAYOUT_EVENT_SET_*` bits
  bool display_none = false;    // `Display::None` or closed `Overlay` (`!OverlayFlags::OPEN`)
  bool pointer_events_none = false;
  bool is_top_layer = false;    // open top-layer overlay root (hoisted out of DOM parent)
  std::vector<uint32_t> children;     // packed `NodeId`s, scene order
  std::vector<uint32_t> paint_order;  // non-promoted children + promoted descendants, CSS 2.1 order
  Rect promoted_local{};              // relative to `stacking_host_id` when promoted
  uint32_t stacking_host_id = 0u;     // 0 = normal logical parent; non-zero = promoted host id
  uint32_t scene_order = 0u;          // index in logical parent's `children`
  int64_t paint_rank = 0;
  int32_t layout_order = 0;
  bool ordered_container = false;
  bool ordered_container_known = false;
  uint8_t promoted_parent_visibility = NV_VISIBILITY_INHERIT;
  uint8_t stacking_barrier_bits = 0u;
  Rect bounds;                        // painted area at the last sync (damage tracking)
  float scroll_x = 0.0f;              // published visual shift of the descendants
  float scroll_y = 0.0f;
  host::StickyConstraint sticky{};
  float sticky_dx = 0.0f;
  float sticky_dy = 0.0f;
  uint64_t touched_pass = 0u;  // damage pass that queued this node's bounds (dedup)
  uint64_t subtree_pass = 0u;  // damage pass that queued every descendant's bounds
  bool has_scroll = false;
  bool is_rtl = false;
  bool synced = false;

  [[nodiscard]] bool wants(NvInteractionEvent ev) const noexcept {
    return !interaction.disabled && !native_semantics.disabled && (interaction.events & host::event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NvScrollEvent ev) const noexcept {
    return !interaction.disabled && (scroll.events & host::event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NvLayoutEvent ev) const noexcept {
    return !interaction.disabled && (layout_events & host::event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool wants(NvDragDropEvent ev) const noexcept {
    return !interaction.disabled && (drag_events & host::event_set_bit(ev)) != 0u;
  }
  [[nodiscard]] bool scrollable() const noexcept {
    return has_scroll || kind == host::NodeKind::Scroll || host::is_scrollable_overflow(visual.overflow_x) ||
           host::is_scrollable_overflow(visual.overflow_y);
  }
  /// Paints overlay scrollbar thumbs: scroll containers (as the Skia backend) unless
  /// `Scrollbars::Never`.
  [[nodiscard]] bool shows_scrollbars() const noexcept {
    return (has_scroll || kind == host::NodeKind::Scroll) && scroll.scrollbars != NV_SCROLLBARS_NEVER;
  }
  [[nodiscard]] bool clips() const noexcept {
    return scrollable() || visual.overflow_x != NV_OVERFLOW_VISIBLE || visual.overflow_y != NV_OVERFLOW_VISIBLE;
  }
  [[nodiscard]] bool has_clip_path() const noexcept { return host::box_shape_active(clip_path_bytes); }
  [[nodiscard]] bool has_border_shape() const noexcept { return host::box_shape_active(border_shape_bytes); }
  [[nodiscard]] bool has_mask_image() const noexcept { return !mask_image_bytes.empty(); }
  [[nodiscard]] const Rect& effective_local() const noexcept { return stacking_host_id != 0u ? promoted_local : local; }
};

/// Where (and how) a node paints: absolute scroll-shifted rect, inherited clip, visibility,
/// accumulated opacity, and the accumulated surface matrix of every `nv.transform` from the root
/// down to this node (its own included): `rect` and `clip` are untransformed layout boxes, painted
/// through `transform` (`clip` through `clip_transform`, the matrix where it was set).
struct PaintFrame {
  Rect rect;
  Rect clip;  // valid when `clipped`
  bool clipped = false;
  bool visible = true;  // resolved `visibility`
  float opacity = 1.0f; // accumulated
  host::Affine2D transform{};
  host::Affine2D clip_transform{};
  host::Mat4 transform_3d{};
  host::Mat4 child_mat_3d{};
  bool has_3d = false;
  bool backface_culled = false;

  /// The frame of `node` under a parent painted at `*this`, scrolled by `(sx, sy)`, clipping
  /// its children when `parent_clips`.
  [[nodiscard]] PaintFrame child(float sx, float sy, bool parent_clips, const WinNodeVisual& node) const noexcept;
  /// The frame of a top-layer overlay root `node` hoisted at `at`.
  [[nodiscard]] static PaintFrame overlay(const Rect& at, const WinNodeVisual& node) noexcept;
  /// `(px, py)` in surface coordinates back in this node's untransformed space; `false` when the
  /// matrix is singular or the node is backface-culled (paints nothing to hit).
  [[nodiscard]] bool local_point(float px, float py, float& lx, float& ly) const noexcept {
    if (backface_culled) return false;
    return has_3d ? transform_3d.unproject_2d(px, py, lx, ly) : transform.inverse_map(px, py, lx, ly);
  }
  [[nodiscard]] bool hit(float px, float py) const noexcept;
  [[nodiscard]] bool hit_outset(float px, float py, host::HitOutset outset) const noexcept;
  /// Surface area `r` (in this frame's untransformed space) paints: its transformed bounding box.
  [[nodiscard]] Rect painted(const Rect& r) const noexcept;
};

/// How far `shadows`' outer shadows paint beyond their box (offset, spread, 3 sigma of blur).
[[nodiscard]] float shadow_reach(std::span<const host::BoxShadow> shadows) noexcept;

class NvWinVisualTree {
 public:
  NvWinVisualTree() = default;

  /// Registers a `WinPaintComponent` or `WinNativeViewComponent` plugin (zero-overhead slot-indexed dispatch).
  bool register_paint_component(std::unique_ptr<WinPaintComponent> component,
                                host::LeafMeasurerBinder* binder = nullptr,
                                host::RuntimeSession* session = nullptr);
  bool register_native_view_component(std::unique_ptr<WinNativeViewComponent> component,
                                      host::LeafMeasurerBinder* binder = nullptr,
                                      host::RuntimeSession* session = nullptr);
  bool register_component(std::unique_ptr<WinPaintComponent> component) {
    return register_paint_component(std::move(component));
  }
  bool register_component(std::unique_ptr<WinNativeViewComponent> component) {
    return register_native_view_component(std::move(component));
  }
  bool register_component(WinComponentBundle bundle) {
    return register_win_component_bundle(*this, std::move(bundle));
  }
  bool register_component(std::vector<WinComponentBundle> bundles) {
    return host::register_component_bundles(*this, std::move(bundles));
  }
  [[nodiscard]] const WinComponentRegistry& components() const noexcept { return components_; }
  [[nodiscard]] WinComponentRegistry& components() noexcept { return components_; }
  /// Releases GPU/device-bound paint-component resources (e.g. D2D render-target reset).
  void prune_paint_resources() noexcept { components_.prune_resources(); }
  /// Broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to registered paint and native plugins.
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
    components_.notify_memory_pressure(level);
  }
  [[nodiscard]] bool has_live_paint() const noexcept { return components_.has_live_paint(); }
  [[nodiscard]] bool drain_leaf_measure_dirty(host::LeafMeasurerBinder& binder, host::RuntimeSession& session) noexcept {
    return components_.drain_leaf_measure_dirty(binder, session);
  }
  bool tick_live_paint() noexcept;

  /// Mirrors `scene` (resources are copied while its guard is held). Returns views created or updated.
  size_t sync(const host::RuntimeSceneGuard& scene, host::PendingScrollQueue* pending_scrolls = nullptr);
  /// Destroys every view.
  void clear();

  /// Collects live text nodes in document pre-order (optionally scoped to one `selection_area_id`),
  /// reusing `out`'s string capacities for zero steady-state allocations.
  void collect_text_nodes(std::vector<host::SelectableTextNode>& out,
                          std::optional<uint32_t> scope_area_id = std::nullopt) const {
    size_t count = 0u;
    auto walk = [&](auto&& self, const WinNodeVisual* v) -> void {
      if (v == nullptr || v->display_none) return;
      if (v->kind == host::NodeKind::Text && !v->text.empty() &&
          (!scope_area_id.has_value() || v->selection_area_id == *scope_area_id)) {
        if (count < out.size()) {
          out[count].node_id = v->id;
          if (out[count].text != v->text) out[count].text.assign(v->text);
          out[count].user_select = v->text_style.user_select;
        } else {
          out.push_back(host::SelectableTextNode{v->id, v->text, v->text_style.user_select});
        }
        ++count;
      }
      for (const uint32_t cid : v->children) self(self, find(cid));
    };
    if (scope_area_id.has_value() && *scope_area_id != 0u) {
      if (const WinNodeVisual* scope = find(*scope_area_id)) walk(walk, scope);
    } else {
      for (const uint32_t cid : root_children_) walk(walk, find(cid));
    }
    out.resize(count);
  }

  /// Applies a live selection highlight span onto `node_id` and returns whether visuals changed.
  bool set_live_selection(uint32_t node_id, std::optional<host::TextHighlightSpan> span) noexcept {
    WinNodeVisual* v = find_mut(node_id);
    if (v == nullptr || v->live_selection == span) return false;
    v->live_selection = span;
    return true;
  }

  [[nodiscard]] const WinNodeVisual* find(uint32_t id) const noexcept;
  [[nodiscard]] size_t size() const noexcept { return tree_.size(); }
  /// `NvSceneView::scene_epoch` of the currently mirrored scene, or `std::nullopt` when empty.
  [[nodiscard]] std::optional<uint32_t> scene_epoch() const noexcept { return tree_.scene_epoch(); }
  [[nodiscard]] uint32_t root_id() const noexcept { return root_id_; }
  [[nodiscard]] uint32_t root_background() const noexcept { return root_background_; }
  [[nodiscard]] const std::optional<host::WideColor>& root_background_wide_color() const noexcept {
    return root_background_wide_color_;
  }
  [[nodiscard]] const Rect& root_rect() const noexcept { return root_rect_; }
  [[nodiscard]] std::span<const uint32_t> root_children() const noexcept { return root_children_; }
  /// The shared top-layer policy over the open overlays of the last sync (paint order, bottom -> top).
  [[nodiscard]] host::TopLayerPolicy top_layer() const noexcept { return tree_.top_layer(); }
  /// Parent inside the same portal layer (`nullptr` at root or open top-layer overlay roots).
  [[nodiscard]] const WinNodeVisual* parent_in_layer(const WinNodeVisual* node) const noexcept {
    return (node == nullptr || node->is_top_layer) ? nullptr : find(node->parent);
  }
  /// Paint-hierarchy parent inside the same portal layer (honors cross-parent stacking promotion).
  [[nodiscard]] const WinNodeVisual* paint_parent_in_layer(const WinNodeVisual* node) const noexcept {
    if (node == nullptr || node->is_top_layer) return nullptr;
    const uint32_t host = node->stacking_host_id != 0u ? node->stacking_host_id : node->parent;
    return host == root_id_ ? nullptr : find(host);
  }
  /// Generic native-view window lifecycle & message hooks (`WinNativeChildHook`).
  void set_native_context(WinNativeSyncContext ctx) noexcept { native_ctx_ = ctx; }
  [[nodiscard]] const WinNativeSyncContext& native_context() const noexcept { return native_ctx_; }
  void set_native_view_handle(uint32_t node_id, WinNativeViewHandle handle) noexcept {
    if (WinNodeVisual* v = find_mut(node_id)) v->native_view = handle;
  }
  void set_native_semantics(uint32_t node_id, WinNativeSemantics sem) noexcept {
    if (WinNodeVisual* v = find_mut(node_id)) v->native_semantics = sem;
  }
  void sync_native_children(float scale);
  void detach_native_children() noexcept;
  bool handle_parent_message(uint32_t msg, uintptr_t wparam, intptr_t lparam, intptr_t* out_result);
  bool handle_native_a11y_action(uint32_t node_id, const WinNativeA11yAction& action);
  bool focus_native_node(uint32_t node_id);
  void blur_native_node(uint32_t node_id);
  [[nodiscard]] bool captures_text_keys(const WinNodeVisual& v) const noexcept;
  [[nodiscard]] bool is_scene_focusable(uint32_t node_id) const noexcept {
    const uint32_t idx = host::node_index(node_id);
    return idx < focusable_facts_.size() && focusable_facts_[idx] != 0u;
  }
  /// Bumped on every visible change (views, scroll offsets); hosts repaint when it moves.
  [[nodiscard]] uint64_t revision() const noexcept { return revision_; }
  [[nodiscard]] uint64_t created_count() const noexcept { return created_; }
  [[nodiscard]] uint64_t updated_count() const noexcept { return updated_; }
  [[nodiscard]] uint64_t destroyed_count() const noexcept { return destroyed_; }
  /// Surface area changed since the last call (old and new bounds of every changed view; the
  /// whole surface after structural root changes); empty when nothing needs repainting.
  [[nodiscard]] Rect take_damage() noexcept;

  /// Visits every node in paint order: `auto state = enter(const WinNodeVisual&, const PaintFrame&)`
  /// (`bool(state)` false skips the descendants), then always `leave(node, frame, state)` after
  /// them. Fully transparent subtrees are skipped. Allocation-free (paint order is precomputed).
  template <class Visitor>
  void walk(Visitor&& visitor) const {
    walk_children(PaintFrame{root_rect_, {}, false, true, 1.0f}, 0.0f, 0.0f, false, root_paint_order_, visitor, 0u);
  }

  /// Visits one open top-layer overlay subtree unclipped at its viewport rect.
  template <class Visitor>
  void walk_overlay(const NvOverlayItem& ov, Visitor&& visitor) const {
    const WinNodeVisual* k = find(ov.node_id);
    if (k == nullptr || k->display_none) return;
    const PaintFrame f = PaintFrame::overlay(Rect::of(ov), *k);
    if (f.opacity <= 0.0f) return;
    auto state = visitor.enter(*k, f);
    if (static_cast<bool>(state)) {
      walk_children(f, k->scroll_x, k->scroll_y, k->clips(), k->paint_order, visitor, 1u);
    }
    visitor.leave(*k, f, state);
  }

  /// Paint frame of node `id` (`nullopt` when unknown).
  [[nodiscard]] std::optional<PaintFrame> frame_of(uint32_t id) const;
  /// Topmost painted node containing `(x, y)`.
  [[nodiscard]] const WinNodeVisual* hit_test(float x, float y) const;
  /// `true` when the topmost painted node at `(x, y)` (or an ancestor in its layer) is a native
  /// component owning primary pointer handling directly.
  [[nodiscard]] bool owns_native_pointer_at(float x, float y, uint32_t* out_hit_id = nullptr) const noexcept;
  /// Nearest ancestor-or-self of `node` within its portal layer matching `pred` (`nullptr` when none).
  template <class Pred>
  [[nodiscard]] const WinNodeVisual* nearest(const WinNodeVisual* node, Pred&& pred) const {
    for (uint32_t hops = 0u; node != nullptr && hops < kMaxDepth; ++hops, node = parent_in_layer(node)) {
      if (pred(*node)) return node;
    }
    return nullptr;
  }
  /// Scroll content extent: the union of the children's rects, at least the container's size.
  [[nodiscard]] std::pair<float, float> content_size(const WinNodeVisual& node) const;
  /// Overlay scrollbar thumbs of `node` painted at `rect` (`nv_scrollbar_thumbs`; none unless it
  /// `shows_scrollbars()` and overflows).
  [[nodiscard]] host::ScrollbarThumbs scrollbar_thumbs(const WinNodeVisual& node, const Rect& rect) const;
  /// Shows a new scroll offset at once (the runtime republishes the same clamped value).
  void set_scroll_offset(uint32_t id, float x, float y);
  /// Node ids whose declarative `Scroll::requested_scroll_seq` changed during the last `sync`.
  [[nodiscard]] std::span<const uint32_t> scroll_seq_changed() const noexcept { return scroll_seq_changed_; }

  struct Adapter : host::ComponentBatchAdapterBase<Adapter, std::unique_ptr<WinNodeVisual>, WinNativeViewHandle,
                                                   WinNativeSyncContext> {
    NvWinVisualTree* tree = nullptr;
    explicit Adapter(NvWinVisualTree* t = nullptr) noexcept : tree(t) {}
    WinComponentRegistry& paint_registry() const noexcept { return tree->components_; }
    WinComponentRegistry& native_registry() const noexcept { return tree->components_; }
    const host::RuntimeSceneGuard* active_scene() const noexcept { return tree->scene_; }
    void invalidate_paint_node(uint32_t nid) noexcept { tree->invalidate_node_paint(nid); }
    WinNativeSyncContext sync_ctx() const noexcept { return tree->native_ctx_; }
    static WinNativeViewHandle* native_slot(Handle& view) noexcept { return &view->native_view; }
    uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables, uint32_t index) const noexcept;
    Handle adopt_mounted(uint32_t id, uint8_t primary_slot, WinNativeViewHandle native_handle,
                         WinNativeViewComponent* native);
    WinNativeViewHandle detach_unmounted(uint32_t id, Handle& view);
    void sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables, Handle& view,
                          uint32_t index);
    Handle create(const host::NodeData& node);
    void update(Handle& view, const host::NodeData& node);
    /// Geometry-only change (`moved_indices`): the parent-relative rect. Absolute rects are never
    /// cached, so a moved container costs one update (its descendants follow in the walk).
    void move(Handle& view, const host::NodeGeometry& node);
    void update_root(const host::NodeData& node);
    void destroy(uint32_t id, Handle& view);
    void set_children(const host::NodeGeometry& parent, Handle* parent_view, std::span<Handle* const> kids);
    void set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries);
  };

 private:
  static constexpr uint32_t kMaxDepth = 512u;

  [[nodiscard]] WinNodeVisual* find_mut(uint32_t id) noexcept;
  [[nodiscard]] std::span<const uint8_t> resource(uint32_t id, host::Key64 kind) const noexcept;
  /// Whether a view must re-read resource `id` it last decoded as `prev` (new id, republished
  /// bytes, or a non-incremental sync: `RetainedTree::resource_unchanged`).
  [[nodiscard]] bool reread(const WinNodeVisual& v, uint32_t prev, uint32_t id) const noexcept {
    return !v.synced || !tree_.resource_unchanged(scene_->reader(), id, prev);
  }
  void invalidate_node_paint(uint32_t node_id) noexcept;
  void apply_scroll_offsets(const host::SceneReader& scene, const host::PendingScrollQueue* pending_scrolls);
  void update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy);
  void refresh_sticky(WinNodeVisual& v, uint32_t index);
  void clear_stacking_state();
  void begin_stacking_sync(const host::SceneReader& scene);
  void sync_node_stacking(WinNodeVisual& v, uint32_t index, uint32_t parent_id);
  void sync_container_ordered(uint32_t node_id, uint32_t index, bool& known, bool& ordered);
  void set_promoted_host(WinNodeVisual& v, uint32_t next_host);
  void forget_stacking_node(uint32_t nid, WinNodeVisual* v);
  void schedule_resort(uint32_t host_id);
  void reconcile_stacking_promotions(const host::SceneReader& scene);
  void rebuild_paint_order(uint32_t host_id, const host::SceneReader* scene);
  void settle_damage();
  /// `v`'s bounds are recomputed (old and new areas damaged) by `settle_damage`; once per pass.
  void touch(WinNodeVisual& v);
  /// `v`'s descendants moved with it (its origin, parent or scroll offset changed): their painted
  /// bounds are recomputed by `settle_damage`. A subtree is walked once per pass, so nested moved
  /// ancestors queue each descendant once.
  void touch_descendants(WinNodeVisual& v);

  template <class Visitor>
  void walk_children(const PaintFrame& frame, float sx, float sy, bool clips, std::span<const uint32_t> ids,
                     Visitor& visitor, uint32_t depth) const {
    if (depth > kMaxDepth) return;
    for (const uint32_t id : ids) {
      const WinNodeVisual* k = find(id);
      if (k == nullptr || k->display_none) continue;
      const PaintFrame f = frame.child(sx, sy, clips, *k);
      if (f.opacity <= 0.0f) continue;
      auto state = visitor.enter(*k, f);
      if (static_cast<bool>(state)) walk_children(f, k->scroll_x, k->scroll_y, k->clips(), k->paint_order, visitor, depth + 1u);
      visitor.leave(*k, f, state);
    }
  }

  host::SceneTables tables_;
  WinComponentRegistry components_;
  host::RetainedTree<Adapter> tree_{host::TreeSyncMode::SnapshotTree};
  Adapter adapter_{this};
  const host::RuntimeSceneGuard* scene_ = nullptr;  // set during `sync`
  uint32_t root_id_ = 0u;
  uint32_t root_background_ = 0u;
  std::optional<host::WideColor> root_background_wide_color_;
  Rect root_rect_;
  std::vector<uint32_t> root_children_;
  std::vector<uint32_t> root_paint_order_;
  bool root_ordered_ = false;
  bool root_ordered_known_ = false;
  std::vector<uint32_t> open_top_layers_;  // overlay roots flagged `is_top_layer` by the last handoff
  WinNativeSyncContext native_ctx_{};
  std::vector<uint32_t> scrolled_;       // nodes with a non-zero published offset
  std::vector<uint32_t> scroll_seq_changed_;  // nodes whose `requested_scroll_seq` changed in the last `sync`
  std::vector<uint8_t> focusable_facts_;  // live `SceneFact::Focusable` per slot
  std::vector<uint32_t> touched_;   // views whose bounds must be recomputed (damage), unique per pass
  uint64_t touch_pass_ = 1u;        // current damage pass (`settle_damage` ends it)
  std::vector<uint32_t> subtree_;   // `touch_descendants` scratch
  std::unordered_set<uint32_t> pending_resort_;  // containers needing paint_order rebuild (deduplicated)
  std::unordered_set<uint32_t> promoted_nodes_;
  std::unordered_map<uint32_t, std::vector<uint32_t>> promoted_by_host_;
  std::unordered_set<uint32_t> stacking_candidates_;
  std::vector<uint32_t> stacking_candidates_scratch_;
  std::unordered_set<uint32_t> comp_anim_sc_nodes_;
  bool any_stacking_dirty_in_sync_ = false;
  std::vector<uint32_t> backdrops_;
  host::StickyScrollIndex sticky_index_;  // nodes with a `backdrop_filter` (damage spreads over them)
  Rect damage_;
  bool full_damage_ = false;
  uint64_t revision_ = 0u;
  uint64_t created_ = 0u;
  uint64_t updated_ = 0u;
  uint64_t destroyed_ = 0u;
};

/// C-ABI-compatible lookup adapter exposing `WinNodeVisual::native_semantics` to Windows UIA
/// (`NvA11yWinNativeSemanticsLookupFn`) without leaking `packages/modules/*` into the backend.
[[nodiscard]] inline int lookup_native_semantics(const NvWinVisualTree* tree, uint32_t node_id,
                                                 uint8_t* out_disabled, uint8_t* out_busy,
                                                 int16_t* out_default_role,
                                                 int8_t* out_focusable) noexcept {
  if (tree == nullptr || node_id == 0u) return 0;
  const WinNodeVisual* v = tree->find(node_id);
  if (v == nullptr) return 0;
  const WinNativeSemantics& sem = v->native_semantics;
  if (!sem.disabled && !sem.busy && !sem.default_role.has_value() && !sem.focusable.has_value()) {
    return 0;
  }
  if (out_disabled != nullptr) *out_disabled = sem.disabled ? 1u : 0u;
  if (out_busy != nullptr) *out_busy = sem.busy ? 1u : 0u;
  if (out_default_role != nullptr) {
    *out_default_role =
        sem.default_role.has_value() ? static_cast<int16_t>(*sem.default_role) : static_cast<int16_t>(-1);
  }
  if (out_focusable != nullptr) {
    *out_focusable =
        sem.focusable.has_value() ? static_cast<int8_t>(*sem.focusable ? 1 : 0) : static_cast<int8_t>(-1);
  }
  return 1;
}

}  // namespace nv::win
