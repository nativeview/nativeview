#include <nv/windows/visual_tree.hpp>

#include <nv/host/mask_cutout.hpp>

#include <cmath>

namespace nv::win {

namespace {

Rect rect_of(const NvLayoutRect& r) noexcept { return Rect{r.x, r.y, r.width, r.height}; }

/// Descendants paint relative to `v`'s origin and `nv.transform` (whose pivot follows a resized
/// box), so their cached damage bounds go stale when either changes.
bool moves_descendants(const WinNodeVisual& v, const Rect& local, const host::Transform2D& transform) noexcept {
  return local.x != v.local.x || local.y != v.local.y || !(v.transform == transform) ||
         (!transform.is_identity() && (local.width != v.local.width || local.height != v.local.height));
}

}  // namespace

float shadow_reach(std::span<const host::BoxShadow> shadows) noexcept {
  float reach = 0.0f;
  for (const host::BoxShadow& s : shadows) {
    if (!s.inset && (s.color >> 24u) != 0u) {
      reach = std::max(reach, std::max(std::fabs(s.offset_x), std::fabs(s.offset_y)) + s.spread_radius +
                                  s.blur_radius * host::kBoxShadowExtentPerBlur);
    }
  }
  return reach;
}

TextPaint TextPaint::from(const host::TextStyle& s) {
  TextPaint p;
  p.color = s.color; p.font_size = s.font_size; p.line_height = s.line_height;
  p.letter_spacing = s.letter_spacing; p.font_family.assign(s.font_family);
  p.max_lines = s.max_lines; p.font_weight = s.font_weight; p.font_style = s.font_style;
  p.white_space = s.white_space; p.word_break = s.word_break; p.overflow_wrap = s.overflow_wrap;
  p.text_align = s.text_align; p.text_decoration = s.text_decoration;
  p.text_decoration_style = s.text_decoration_style; p.user_select = s.user_select;
  return p;
}

TextPaint TextPaint::from(const NvTextParagraphView& para, const NvTextRun& run) {
  host::TextStyle t;
  t.font_size = run.font_size;
  t.line_height = host::LengthValue{run.line_height_unit == NV_LINE_HEIGHT_POINTS    ? NV_LENGTH_POINTS
                                    : run.line_height_unit == NV_LINE_HEIGHT_PERCENT ? NV_LENGTH_PERCENT
                                                                                      : NV_LENGTH_AUTO,
                                    run.line_height};
  t.letter_spacing = run.letter_spacing;
  t.font_family = host::run_font_family_view(para, run);
  t.max_lines = para.max_lines;
  t.font_weight = run.font_weight;
  t.font_style = run.font_style;
  t.white_space = para.white_space;
  t.word_break = para.word_break;
  t.overflow_wrap = para.overflow_wrap;
  t.text_align = para.text_align;
  t.text_decoration = run.text_decoration;
  t.text_decoration_style = run.text_decoration_style;
  TextPaint out = from(t);
  out.font_variations = host::run_variations(para, run);
  out.font_features = host::run_features(para, run);
  return out;
}

// --- NvWinVisualTree ------------------------------------------------------------------------

bool NvWinVisualTree::register_paint_component(std::unique_ptr<WinPaintComponent> component,
                                               host::LeafMeasurerBinder* binder, host::RuntimeSession* session) {
  if (!components_.register_paint(std::move(component), binder, session)) return false;
  tree_.force_resync();
  return true;
}

bool NvWinVisualTree::register_native_view_component(std::unique_ptr<WinNativeViewComponent> component,
                                                     host::LeafMeasurerBinder* binder, host::RuntimeSession* session) {
  if (!components_.register_native(std::move(component), binder, session)) return false;
  tree_.force_resync();
  return true;
}

bool NvWinVisualTree::owns_native_pointer_at(float x, float y, uint32_t* out_hit_id) const noexcept {
  const WinNodeVisual* hit = hit_test(x, y);
  if (out_hit_id != nullptr) *out_hit_id = hit != nullptr ? hit->id : 0u;
  for (const WinNodeVisual* v = hit; v != nullptr; v = parent_in_layer(v)) {
    if (v->primary_slot != NV_PRIMARY_SLOT_NONE &&
        components_.owns_native_pointer(v->primary_slot, v->id, v->native_view)) {
      return true;
    }
  }
  return false;
}

void NvWinVisualTree::invalidate_node_paint(uint32_t node_id) noexcept {
  WinNodeVisual* v = find_mut(node_id);
  if (v == nullptr) return;
  ++v->redraw_count;
  touch(*v);
  ++revision_;
}

bool NvWinVisualTree::tick_live_paint() noexcept {
  if (!components_.has_live_paint()) return false;
  const host::PaintInvalidator inv{
      [](void* ctx, uint32_t nid) noexcept { static_cast<NvWinVisualTree*>(ctx)->invalidate_node_paint(nid); }, this};
  components_.invalidate_live_nodes(inv);
  settle_damage();
  return components_.has_live_paint();
}

size_t NvWinVisualTree::sync(const host::RuntimeSceneGuard& scene, host::PendingScrollQueue* pending_scrolls) {
  scroll_seq_changed_.clear();
  scene_ = &scene;
  begin_stacking_sync(scene.reader());
  const size_t n = tree_.sync(scene.reader(), tables_, adapter_);
  reconcile_stacking_promotions(scene.reader());
  if (const uint32_t nc = scene.reader().node_capacity(); n > 0u || focusable_facts_.size() != nc) {
    focusable_facts_.resize(nc);
    for (uint32_t i = 0u; i < nc; ++i) focusable_facts_[i] = scene.reader().facts().focusable_at(i);
  }
  if (pending_scrolls != nullptr) {
    for (const uint32_t id : scroll_seq_changed_) pending_scrolls->erase(id);
  }
  apply_scroll_offsets(scene.reader(), pending_scrolls);
  if (!sticky_index_.empty()) {
    sticky_index_.refresh_all(
        scene.reader(),
        [&](uint32_t sc_id) -> std::pair<float, float> {
          if (const WinNodeVisual* sc = find(sc_id)) return {sc->scroll_x, sc->scroll_y};
          const NvScrollOffset off = scene.reader().scroll_offset(sc_id); return {off.x, off.y};
        },
        [&](uint32_t nid, const host::StickyConstraint& c, float dx, float dy) {
          if (WinNodeVisual* n = find_mut(nid)) { n->sticky = c; n->sticky_dx = dx; n->sticky_dy = dy; touch(*n); touch_descendants(*n); }
        });
  }
  scene_ = nullptr;
  settle_damage();
  return n;
}

void NvWinVisualTree::clear() {
  tree_.clear(adapter_); components_.clear_plugins(); components_.reset_binding();
  root_children_.clear(); open_top_layers_.clear();
  clear_stacking_state();
  scrolled_.clear(); scroll_seq_changed_.clear(); focusable_facts_.clear();
  touched_.clear(); ++touch_pass_; backdrops_.clear(); sticky_index_.clear();
  root_id_ = 0u; root_background_ = 0u; root_background_wide_color_.reset(); full_damage_ = true;
  ++revision_;
}

const WinNodeVisual* NvWinVisualTree::find(uint32_t id) const noexcept {
  return const_cast<NvWinVisualTree*>(this)->find_mut(id);
}

WinNodeVisual* NvWinVisualTree::find_mut(uint32_t id) noexcept {
  Adapter::Handle* h = tree_.find(id);
  return h != nullptr ? h->get() : nullptr;
}

std::span<const uint8_t> NvWinVisualTree::resource(uint32_t id, host::Key64 kind) const noexcept {
  return host::scene_resource_bytes(scene_, id, kind);
}

std::optional<PaintFrame> NvWinVisualTree::frame_of(uint32_t id) const {
  const WinNodeVisual* chain[kMaxDepth];
  uint32_t depth = 0u;
  for (const WinNodeVisual* n = find(id); n != nullptr && depth < kMaxDepth; n = paint_parent_in_layer(n)) {
    chain[depth++] = n;
  }
  if (depth == 0u) return std::nullopt;
  PaintFrame f{root_rect_, {}, false, true, 1.0f};
  float sx = 0.0f, sy = 0.0f;
  bool clips = false;
  if (const NvOverlayItem* ov = chain[depth - 1u]->is_top_layer ? top_layer().find(chain[depth - 1u]->id) : nullptr) {
    const WinNodeVisual& root_ov = *chain[--depth];
    f = PaintFrame::overlay(Rect::of(*ov), root_ov);
    sx = root_ov.scroll_x;
    sy = root_ov.scroll_y;
    clips = root_ov.clips();
  }
  while (depth-- > 0u) {
    f = f.child(sx, sy, clips, *chain[depth]);
    sx = chain[depth]->scroll_x;
    sy = chain[depth]->scroll_y;
    clips = chain[depth]->clips();
  }
  return f;
}

const WinNodeVisual* NvWinVisualTree::hit_test(float x, float y) const {
  constexpr size_t kMaxOutsets = 8u;
  struct Hit {
    const NvWinVisualTree* tree;
    float x, y;
    const WinNodeVisual* top = nullptr;
    const WinNodeVisual* outsets[kMaxOutsets]{};
    size_t outset_len = 0u;
    void record_outset(const WinNodeVisual* n) noexcept {
      if (outset_len < kMaxOutsets) {
        outsets[outset_len++] = n;
      } else {
        for (size_t i = 1u; i < kMaxOutsets; ++i) outsets[i - 1u] = outsets[i];
        outsets[kMaxOutsets - 1u] = n;
      }
    }
    bool enter(const WinNodeVisual& n, const PaintFrame& f) {
      float lx = 0.0f, ly = 0.0f;  // through the node's `nv.transform`: it hits where it paints
      if (!f.local_point(x, y, lx, ly)) return false;
      const float rx = lx - f.rect.x, ry = ly - f.rect.y;
      if (n.has_clip_path() && !host::box_shape_contains_point(n.clip_path_bytes, rx, ry, f.rect.width, f.rect.height)) return false;
      if (n.has_mask_image() && !host::cutout_mask_contains_point(n.mask_image_bytes, rx, ry, f.rect.width, f.rect.height)) return false;
      const bool in_shape = !n.has_border_shape() || host::box_shape_contains_point(n.border_shape_bytes, rx, ry, f.rect.width, f.rect.height);
      if (!n.pointer_events_none) {
        if (f.hit(x, y) && in_shape) top = &n;
        else if (f.hit_outset(x, y, n.interaction.hit_outset)) record_outset(&n);
      }
      return !n.clips() || (f.rect.contains(lx, ly) && in_shape);  // nothing under a clip outside its box/shape is hit
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
    [[nodiscard]] const WinNodeVisual* resolve() const noexcept {
      if (outset_len == 0u) return top;
      if (top == nullptr) return outsets[outset_len - 1u];
      for (size_t i = outset_len; i-- > 0u;) {
        const WinNodeVisual* cur = tree->parent_in_layer(outsets[i]);
        for (uint32_t hops = 0u; cur != nullptr && hops < kMaxDepth; ++hops, cur = tree->parent_in_layer(cur)) {
          if (cur == top) return outsets[i];
        }
      }
      return top;
    }
  };
  const auto overlays = top_layer().overlays();
  for (size_t i = overlays.size(); i-- > 0u;) {
    Hit ov_hit{this, x, y};
    walk_overlay(overlays[i], ov_hit);
    if (const WinNodeVisual* resolved = ov_hit.resolve(); resolved != nullptr) return resolved;
    if (host::overlay_blocks_input(overlays[i])) return nullptr;  // modal barrier / scrim
    // A non-modal overlay covers what it paints: its transformed box, not its layout rect.
    if (const WinNodeVisual* root = find(overlays[i].node_id)) {
      const PaintFrame ovf = PaintFrame::overlay(Rect::of(overlays[i]), *root);
      float lx = 0.0f, ly = 0.0f;
      if (ovf.hit(x, y) && ovf.local_point(x, y, lx, ly) &&
          (!root->has_clip_path() || host::box_shape_contains_point(root->clip_path_bytes, lx - ovf.rect.x, ly - ovf.rect.y, ovf.rect.width, ovf.rect.height)) &&
          (!root->has_mask_image() || host::cutout_mask_contains_point(root->mask_image_bytes, lx - ovf.rect.x, ly - ovf.rect.y, ovf.rect.width, ovf.rect.height))) {
        return nullptr;
      }
    }
  }
  Hit hit{this, x, y};
  walk(hit);
  return hit.resolve();
}

host::ScrollbarThumbs NvWinVisualTree::scrollbar_thumbs(const WinNodeVisual& node, const Rect& rect) const {
  if (!node.shows_scrollbars() || rect.empty()) return {};
  auto [cw, ch] = content_size(node);
  const bool allow_x = node.has_scroll
                           ? (node.scroll.axes == NV_SCROLL_AXES_HORIZONTAL || node.scroll.axes == NV_SCROLL_AXES_BOTH)
                           : host::is_scrollable_overflow(node.visual.overflow_x);
  const bool allow_y = node.has_scroll
                           ? (node.scroll.axes == NV_SCROLL_AXES_VERTICAL || node.scroll.axes == NV_SCROLL_AXES_BOTH)
                           : (host::is_scrollable_overflow(node.visual.overflow_y) || node.kind == host::NodeKind::Scroll);
  if (!allow_x) cw = rect.width;
  if (!allow_y) ch = rect.height;
  return host::scrollbar_thumbs_rtl(rect.layout(), node.scroll_x, node.scroll_y, cw, ch, node.is_rtl);
}

std::pair<float, float> NvWinVisualTree::content_size(const WinNodeVisual& node) const {
  float min_x = 0.0f, w = node.local.width, h = node.local.height;
  for (const uint32_t id : node.children) {
    if (const WinNodeVisual* c = find(id); c != nullptr && !c->display_none && !c->is_top_layer) {
      if (node.is_rtl) min_x = std::min(min_x, c->local.x);
      w = std::max(w, c->local.right());
      h = std::max(h, c->local.bottom());
    }
  }
  if (node.is_rtl) w = std::max(w, node.local.width - min_x);
  return {w, h};
}

// --- RetainedTree adapter --------------------------------------------------------------------

void NvWinVisualTree::sync_native_children(float scale) {
  native_ctx_.scale = scale;
  components_.for_each_native([&](WinNativeViewComponent& c) {
    if (auto* hook = dynamic_cast<WinNativeChildHook*>(&c)) hook->sync_native_children(native_ctx_, *this);
  });
}

void NvWinVisualTree::detach_native_children() noexcept {
  native_ctx_.parent_hwnd = nullptr;
  native_ctx_.on_tab = nullptr;
  native_ctx_.on_focus = nullptr;
  native_ctx_.window_user = nullptr;
  components_.for_each_native([&](WinNativeViewComponent& c) {
    if (auto* hook = dynamic_cast<WinNativeChildHook*>(&c)) hook->detach_native_children();
  });
  tree_.for_each_view([](Adapter::Handle& v) { if (v) v->native_view = {}; });
}

bool NvWinVisualTree::handle_parent_message(uint32_t msg, uintptr_t wparam, intptr_t lparam, intptr_t* out_result) {
  bool handled = false;
  components_.for_each_native([&](WinNativeViewComponent& c) {
    if (handled) return;
    if (auto* hook = dynamic_cast<WinNativeChildHook*>(&c)) {
      handled = hook->handle_parent_message(native_ctx_, msg, wparam, lparam, out_result);
    }
  });
  return handled;
}

bool NvWinVisualTree::handle_native_a11y_action(uint32_t node_id, const WinNativeA11yAction& action) {
  WinNodeVisual* v = find_mut(node_id);
  if (v == nullptr) return false;
  if (auto* native = components_.native_for_slot(v->primary_slot)) {
    if (auto* hook = dynamic_cast<WinNativeChildHook*>(native)) {
      return hook->handle_a11y_action(native_ctx_, node_id, action);
    }
  }
  return false;
}

bool NvWinVisualTree::focus_native_node(uint32_t node_id) {
  WinNodeVisual* v = find_mut(node_id);
  if (v == nullptr) return false;
  return components_.focus_native(v->primary_slot, native_ctx_, v->native_view);
}

void NvWinVisualTree::blur_native_node(uint32_t node_id) {
  WinNodeVisual* v = find_mut(node_id);
  if (v == nullptr) return;
  components_.blur_native(v->primary_slot, native_ctx_, v->native_view);
}

bool NvWinVisualTree::captures_text_keys(const WinNodeVisual& v) const noexcept {
  return v.interaction.captures_text_keys || components_.captures_text_keys(v.primary_slot, v.native_view);
}

uint16_t NvWinVisualTree::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                           uint32_t index) const noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row != nullptr) {
    if (auto* native = tree->components_.native_for_slot(row->primary_slot)) {
      return native->subtag(scene, tables, index);
    }
  }
  return 0u;
}

NvWinVisualTree::Adapter::Handle NvWinVisualTree::Adapter::adopt_mounted(uint32_t id, uint8_t primary_slot,
                                                                           WinNativeViewHandle native_handle,
                                                                           WinNativeViewComponent*) {
  auto v = std::make_unique<WinNodeVisual>();
  v->id = id;
  v->primary_slot = primary_slot;
  v->native_view = native_handle;
  ++tree->created_;
  return v;
}

WinNativeViewHandle NvWinVisualTree::Adapter::detach_unmounted(uint32_t id, Handle& view) {
  WinNativeViewHandle nh{};
  if (view != nullptr) {
    nh = view->native_view;
    destroy(id, view);
  }
  return nh;
}

void NvWinVisualTree::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables,
                                                 Handle& view, uint32_t index) {
  if (!view) return;
  const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, index);
  const host::NodeData node = host::read_node(scene, tables, index, ts);
  update(view, node);
}

NvWinVisualTree::Adapter::Handle NvWinVisualTree::Adapter::create(const host::NodeData& node) {
  auto v = std::make_unique<WinNodeVisual>();
  v->id = node.id;
  v->kind = node.kind;
  ++tree->created_;
  return v;
}

void NvWinVisualTree::Adapter::update(Handle& handle, const host::NodeData& node) {
  WinNodeVisual& v = *handle;
  ++tree->updated_;
  ++tree->revision_;
  tree->touch(v);
  // A visibility / opacity change repaints descendants that may overflow this node's bounds.
  if (v.synced && !v.children.empty() &&
      (v.display_none != node.display_none || v.visual.opacity != node.visual.opacity ||
       v.visual.visibility != node.visual.visibility)) {
    tree->full_damage_ = true;
  }
  v.display_none = node.display_none;
  const bool reparented = v.synced && v.parent != node.parent;
  v.parent = node.parent;
  const Rect local = rect_of(node.local);
  if ((reparented || local != v.local) && !tree->promoted_nodes_.empty()) tree->any_stacking_dirty_in_sync_ = true;
  if (reparented || (v.synced && moves_descendants(v, local, node.transform))) tree->touch_descendants(v);
  v.local = local;
  v.transform = node.transform;
  v.content = rect_of(node.content);
  // Resources are re-read when their id changed or the frame republished them (same id, new bytes).
  if (tree->reread(v, v.shadows_res, node.visual.box_shadows)) {
    v.shadows_res = node.visual.box_shadows;
    host::assign_box_shadows(v.shadows, tree->resource(node.visual.box_shadows, host::kBoxShadowsKind));
  }
  // `filter` / `backdrop_filter`: the stage chains lowered in core (`nv.res.filter_list`).
  const auto reread_filter = [&](uint32_t& applied, uint32_t res_id, std::vector<host::FilterStage>& out) {
    if (!tree->reread(v, applied, res_id)) return false;
    applied = res_id;
    const host::FilterStages stages =
        res_id != 0u ? host::read_filter_stages(tree->resource(res_id, host::kFilterListKind)) : host::FilterStages{};
    out.assign(stages.begin(), stages.end());
    return true;
  };
  if (reread_filter(v.filter_res, node.visual.filter, v.filter)) {
    v.filter_outset = host::filter_paint_outset(v.filter);
    if (v.synced) tree->touch_descendants(v);  // their paint spreads by the new outset
  }
  const bool had_backdrop = !v.backdrop_filter.empty();
  if (reread_filter(v.backdrop_filter_res, node.visual.backdrop_filter, v.backdrop_filter) &&
      had_backdrop != !v.backdrop_filter.empty()) {
    if (had_backdrop) std::erase(tree->backdrops_, v.id);
    else tree->backdrops_.push_back(v.id);
  }
  // `clip_path` and `border_shape` are both `nv.res.box_shape` resources.
  const auto reread_box_shape = [&](uint32_t& applied, uint32_t res_id, std::vector<uint8_t>& bytes) {
    if (!tree->reread(v, applied, res_id)) return;
    applied = res_id;
    bytes.clear();
    if (res_id != 0u) {
      const auto raw = tree->resource(res_id, host::kBoxShapeKind);
      bytes.assign(raw.begin(), raw.end());
    }
  };
  reread_box_shape(v.clip_path_res, node.visual.clip_path, v.clip_path_bytes);
  reread_box_shape(v.border_shape_res, node.visual.border_shape, v.border_shape_bytes);
  if (tree->reread(v, v.mask_image_res, node.visual.mask_image)) {
    v.mask_image_res = node.visual.mask_image;
    v.mask_image_bytes.clear();
    if (node.visual.mask_image != 0u) {
      const auto raw = tree->resource(node.visual.mask_image, host::kMaskImageKind);
      v.mask_image_bytes.assign(raw.begin(), raw.end());
    }
  }
  if (tree->reread(v, v.background_fill_res, node.visual.background_fill)) {
    v.background_fill_res = node.visual.background_fill;
    v.background_wide_color.reset();
    v.background_solid_override.reset();
    v.background_gradient.reset();
    if (node.visual.background_fill != 0u) {
      if (auto fill = host::decode_background_fill(
              tree->resource(node.visual.background_fill, host::kBackgroundFillKind))) {
        if (fill->kind == host::BackgroundFill::Kind::WideSolid) v.background_wide_color = fill->wide_solid;
        else if (fill->kind == host::BackgroundFill::Kind::Solid) v.background_solid_override = fill->solid_rgba;
        else v.background_gradient = std::move(*fill);
      }
    }
  }
  if (tree->reread(v, v.box_borders_res, node.visual.box_borders)) {
    v.box_borders_res = node.visual.box_borders;
    v.box_borders = node.visual.box_borders != 0u
                        ? host::decode_box_borders(tree->resource(node.visual.box_borders, host::kBoxBordersKind))
                        : std::nullopt;
  }
  const bool is_rtl = tree->scene_ != nullptr && host::effective_is_rtl(tree->scene_->reader(), tree->tables_.layout, node.index);
  v.is_rtl = is_rtl;
  v.resolved_borders = host::resolve_box_borders(
      node.visual.border_width, node.visual.border_color, node.visual.border_style,
      v.box_borders ? &*v.box_borders : nullptr, is_rtl,
      node.visual.border_corner_join == NV_BORDER_CORNER_JOIN_FOLLOW_CURVE);
  const float outline_reach =
      (node.visual.outline_style != NV_BORDER_STYLE_NONE && node.visual.outline_width > 0.0f &&
       (node.visual.outline_color >> 24u) != 0u)
          ? std::max(0.0f, node.visual.outline_offset + node.visual.outline_width)
          : 0.0f;
  const float ring_reach = v.resolved_borders.ring.outset_extent();
  v.shadow_reach = std::max({shadow_reach(v.shadows), outline_reach, ring_reach}) + v.filter_outset;
  v.visual = node.visual;
  if (v.background_solid_override.has_value()) v.visual.background = *v.background_solid_override;
  std::vector<host::FontSetting> prev_fv = std::move(v.text_style.font_variations);
  std::vector<host::FontSetting> prev_ff = std::move(v.text_style.font_features);
  v.text_style = TextPaint::from(node.text_style);
  // `nv.res.font_variations` and `nv.res.font_features` share one wire format (features: integers).
  const auto settings = [&](uint32_t res, bool features) {
    const auto bytes = tree->resource(res, features ? host::kFontFeaturesKind : host::kFontVariationsKind);
    auto dec = res == 0u ? std::nullopt : host::decode_font_settings(bytes, features);
    return dec ? std::move(*dec) : std::vector<host::FontSetting>{};
  };
  const bool fv_changed = tree->reread(v, v.font_variations_res, node.text_style.font_variations);
  const bool ff_changed = tree->reread(v, v.font_features_res, node.text_style.font_features);
  v.font_variations_res = node.text_style.font_variations;
  v.font_features_res = node.text_style.font_features;
  v.text_style.font_variations = fv_changed ? settings(node.text_style.font_variations, false) : std::move(prev_fv);
  v.text_style.font_features = ff_changed ? settings(node.text_style.font_features, true) : std::move(prev_ff);
  v.dark_scheme = tree->scene_ != nullptr && host::resolve_node_is_dark(tree->scene_->reader(), node.index);
  v.selection_area_id = tree->scene_ != nullptr ? host::enclosing_selection_area_id(tree->scene_->reader(), node.index) : 0u;
  const uint32_t hl_res = tree->scene_ != nullptr ? host::read_text_highlight_res(tree->scene_->reader(), node.index) : 0u;
  if (tree->reread(v, v.highlights_res, hl_res)) {
    v.highlights_res = hl_res;
    if (hl_res == 0u) v.highlights.clear();
    else (void)host::decode_text_highlights(tree->resource(hl_res, host::kTextHighlightsResKind), v.highlights);
  }
  v.text.assign(node.text);
  v.text_runs.clear();
  if (node.paragraph.has_value() && host::paragraph_needs_runs(*node.paragraph, node.text_style)) {
    const NvTextParagraphView& pv = *node.paragraph;
    v.text_runs.reserve(pv.run_count);
    for (uint32_t i = 0u; i < pv.run_count; ++i) {
      const NvTextRun& r = pv.runs[i];
      const std::string_view run_fam =
          r.font_family != 0u
              ? host::decode_text_res(tree->resource(r.font_family, host::kTextResKind)).value_or(std::string_view{})
              : host::run_font_family_view(pv, r);
      v.text_runs.push_back(WinTextRun{r.text_off, r.text_len, r.color, r.background, r.font_size, r.letter_spacing,
                                       r.font_weight, r.font_style, r.text_decoration, r.text_decoration_style, r.run_flags,
                                       std::string(run_fam),
                                       settings(r.font_variations, false), settings(r.font_features, true),
                                       r.baseline_shift, r.line_height, r.line_height_unit, host::TextLines::of(r)});
      if ((r.run_flags & NV_TEXT_RUN_FLAG_HIDDEN) == 0u && v.text_runs.back().lines.own()) {
        v.shadow_reach = std::max(v.shadow_reach, v.text_runs.back().lines.reach());
      }
    }
  }
  v.kind = node.kind;
  if (const NvNodeRow* row = tree->scene_ != nullptr ? tree->scene_->reader().row(node.index) : nullptr) {
    v.primary_slot = row->primary_slot;
    v.active_paint = tree->components_.active_paint_mask(*row);
  } else {
    v.primary_slot = NV_PRIMARY_SLOT_NONE;
    v.active_paint = {};
  }
  tree->sync_node_stacking(v, node.index, node.parent);
  const uint32_t prev_req_seq = v.scroll.requested_seq;
  v.has_scroll = node.has_scroll;
  v.scroll = node.scroll;
  if (v.synced && node.scroll.requested_seq != prev_req_seq) {
    tree->scroll_seq_changed_.push_back(v.id);
  }
  v.interaction = node.interaction;
  v.pointer_events_none = node.pointer_events_none;
  v.a11y_expanded = node.a11y.present ? node.a11y.expanded : std::nullopt;
  v.native_semantics = {};
  v.drag_events = node.drag_drop.events;
  v.draggable = node.drag_drop.draggable;
  v.drag_accept = node.drag_drop.accept;
  v.drop_effect = node.drag_drop.drop_effect;
  v.layout_events = node.layout_events;
  tree->refresh_sticky(v, node.index);
  v.synced = true;
}

void NvWinVisualTree::Adapter::move(Handle& handle, const host::NodeGeometry& node) {
  WinNodeVisual& v = *handle;
  const Rect local = rect_of(node.local);
  if (local != v.local && !tree->promoted_nodes_.empty()) tree->any_stacking_dirty_in_sync_ = true;
  if (moves_descendants(v, local, node.transform)) tree->touch_descendants(v);
  v.local = local;
  v.transform = node.transform;
  v.content = rect_of(node.content);
  tree->sync_node_stacking(v, node.index, v.parent);
  tree->refresh_sticky(v, node.index);
  tree->touch(v);
  ++tree->revision_;
}

void NvWinVisualTree::Adapter::update_root(const host::NodeData& node) {
  tree->root_id_ = node.id;
  tree->sync_container_ordered(node.id, node.index, tree->root_ordered_known_, tree->root_ordered_);
  tree->root_background_ = node.visual.background;
  tree->root_background_wide_color_.reset();
  if (node.visual.background_fill != 0u) {
    if (const auto fill = host::decode_background_fill(
            tree->resource(node.visual.background_fill, host::kBackgroundFillKind))) {
      if (fill->kind == host::BackgroundFill::Kind::WideSolid) tree->root_background_wide_color_ = fill->wide_solid;
      else if (fill->kind == host::BackgroundFill::Kind::Solid) tree->root_background_ = fill->solid_rgba;
    }
  }
  tree->root_rect_ = rect_of(node.rect);
  tree->full_damage_ = true;
  ++tree->revision_;
}

void NvWinVisualTree::Adapter::destroy(uint32_t id, Handle& handle) {
  if (handle != nullptr) {
    tree->damage_ = tree->damage_.unite(handle->bounds);
    if (!handle->backdrop_filter.empty()) std::erase(tree->backdrops_, handle->id);
  }
  tree->forget_stacking_node(id, handle.get());
  tree->pending_resort_.erase(id);
  tree->mark_stacking_dirty();
  tree->sticky_index_.erase(id);
  handle.reset();
  ++tree->destroyed_;
  ++tree->revision_;
}

void NvWinVisualTree::Adapter::set_children(const host::NodeGeometry&, Handle* parent_view,
                                             std::span<Handle* const> kids) {
  std::vector<uint32_t>& out = parent_view != nullptr ? (*parent_view)->children : tree->root_children_;
  out.clear();
  for (uint32_t i = 0u; i < kids.size(); ++i) {
    (*kids[i])->scene_order = i;
    out.push_back((*kids[i])->id);
  }
  if (parent_view != nullptr) {
    tree->schedule_resort((*parent_view)->id);
    tree->touch(**parent_view);  // reordered children repaint inside the parent
  } else {
    tree->schedule_resort(tree->root_id_);
    tree->full_damage_ = true;
  }
  tree->mark_stacking_dirty();
  ++tree->revision_;
}

void NvWinVisualTree::Adapter::set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries) {
  // Overlay geometry and flags live in `top_layer()`; only the hoisted-root flag is per view.
  for (const uint32_t id : tree->open_top_layers_) {
    if (WinNodeVisual* v = tree->find_mut(id)) {
      v->is_top_layer = false;
      tree->schedule_resort(v->stacking_host_id != 0u ? v->stacking_host_id : v->parent);
    }
  }
  tree->open_top_layers_.clear();
  for (const auto& e : entries) {
    if (e.handle == nullptr || !(*e.handle)) continue;
    WinNodeVisual& v = **e.handle;
    v.is_top_layer = true;
    tree->schedule_resort(v.stacking_host_id != 0u ? v.stacking_host_id : v.parent);
    if (v.stacking_host_id != 0u) tree->any_stacking_dirty_in_sync_ = true;
    tree->open_top_layers_.push_back(e.item.node_id);
  }
  tree->full_damage_ = true;
  ++tree->revision_;
}

}  // namespace nv::win
