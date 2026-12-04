#include "NveWinVisualTree.hpp"

#include <cmath>

namespace nve::win {

namespace {

Rect rect_of(const NveLayoutRect& r) noexcept { return Rect{r.x, r.y, r.width, r.height}; }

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
  p.color = s.color;
  p.font_size = s.font_size;
  p.line_height = s.line_height;
  p.letter_spacing = s.letter_spacing;
  p.font_family.assign(s.font_family);
  p.max_lines = s.max_lines;
  p.font_weight = s.font_weight;
  p.font_style = s.font_style;
  p.white_space = s.white_space;
  p.word_break = s.word_break;
  p.overflow_wrap = s.overflow_wrap;
  p.text_align = s.text_align;
  p.text_decoration = s.text_decoration;
  return p;
}

TextPaint TextPaint::from(const NveTextParagraphView& para, const NveTextRun& run) {
  host::TextStyle t;
  t.font_size = run.font_size;
  t.line_height = host::LengthValue{run.line_height_unit == NVE_LINE_HEIGHT_POINTS    ? NVE_LENGTH_POINTS
                                    : run.line_height_unit == NVE_LINE_HEIGHT_PERCENT ? NVE_LENGTH_PERCENT
                                                                                      : NVE_LENGTH_AUTO,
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
  return from(t);
}

WinImageSource WinImageSource::from(const host::ImageSource& src) {
  if (src.url.empty() && src.encoded.empty()) return WinImageSource{};
  WinImageSource out;
  out.url.assign(src.url);
  out.encoded.assign(src.encoded.begin(), src.encoded.end());
  out.key = host::image_cache_key(src);
  return out;
}

PaintFrame PaintFrame::child(float sx, float sy, bool parent_clips, const WinNodeVisual& node) const noexcept {
  PaintFrame f;
  f.rect = Rect{rect.x + node.local.x - sx, rect.y + node.local.y - sy, node.local.width, node.local.height};
  f.clip = clip;
  f.clipped = clipped;
  if (parent_clips) {
    f.clip = clipped ? clip.intersect(rect) : rect;
    f.clipped = true;
  }
  const uint8_t vis = node.visual.visibility;
  f.visible = node.display_none               ? false
              : vis == NVE_VISIBILITY_HIDDEN  ? false
              : vis == NVE_VISIBILITY_VISIBLE ? true
                                              : visible;
  f.opacity = opacity * node.visual.opacity;
  return f;
}

std::optional<ImagePlacement> place_image(uint8_t fit, const Rect& dst, float iw, float ih) noexcept {
  if (dst.empty() || !(iw > 0.0f) || !(ih > 0.0f) || !std::isfinite(iw) || !std::isfinite(ih)) return std::nullopt;
  const Rect full{0.0f, 0.0f, iw, ih};
  const auto centered = [&](float w, float h) {
    return Rect{dst.x + (dst.width - w) * 0.5f, dst.y + (dst.height - h) * 0.5f, w, h};
  };
  const auto natural = [&] {  // unscaled, centered, cropped to `dst`
    const float w = std::min(dst.width, iw), h = std::min(dst.height, ih);
    return ImagePlacement{centered(w, h), Rect{(iw - w) * 0.5f, (ih - h) * 0.5f, w, h}};
  };
  const auto contain = [&] {
    const float s = std::min(dst.width / iw, dst.height / ih);
    return ImagePlacement{centered(iw * s, ih * s), full};
  };
  switch (fit) {
    case NVE_IMAGE_FIT_FILL: return ImagePlacement{dst, full};
    case NVE_IMAGE_FIT_CONTAIN: return contain();
    case NVE_IMAGE_FIT_NONE: return natural();
    case NVE_IMAGE_FIT_SCALE_DOWN: return iw <= dst.width && ih <= dst.height ? natural() : contain();
    default: {  // cover: fill `dst`, crop the centred source
      const float s = std::max(dst.width / iw, dst.height / ih);
      const float w = std::min(iw, dst.width / s), h = std::min(ih, dst.height / s);
      return ImagePlacement{dst, Rect{(iw - w) * 0.5f, (ih - h) * 0.5f, w, h}};
    }
  }
}

// --- NveWinVisualTree ------------------------------------------------------------------------

bool NveWinVisualTree::register_paint_component(std::unique_ptr<WinPaintComponent> component) {
  if (!components_.register_paint(std::move(component))) return false;
  tree_.force_resync();
  return true;
}

bool NveWinVisualTree::register_native_view_component(std::unique_ptr<WinNativeViewComponent> component) {
  if (!components_.register_native(std::move(component))) return false;
  tree_.force_resync();
  return true;
}

void NveWinVisualTree::invalidate_node_paint(uint32_t node_id) noexcept {
  WinNodeVisual* v = find_mut(node_id);
  if (v == nullptr) return;
  ++v->redraw_count;
  touch(*v);
  ++revision_;
}

size_t NveWinVisualTree::sync(const host::RuntimeSceneGuard& scene) {
  scene_ = &scene;
  const size_t n = tree_.sync(scene.reader(), tables_, adapter_);
  apply_scroll_offsets(scene.reader());
  scene_ = nullptr;
  for (const uint32_t parent : resort_) {
    if (parent == root_id_) {
      resort(root_paint_order_, root_children_);
    } else if (WinNodeVisual* p = find_mut(parent)) {
      resort(p->paint_order, p->children);
    }
  }
  resort_.clear();
  settle_damage();
  return n;
}

void NveWinVisualTree::clear() {
  tree_.clear(adapter_);
  components_.clear_plugins();
  root_children_.clear();
  root_paint_order_.clear();
  open_top_layers_.clear();
  text_inputs_.clear();
  scrolled_.clear();
  touched_.clear();
  ++touch_pass_;
  resort_.clear();
  root_id_ = 0u;
  root_background_ = 0u;
  full_damage_ = true;
  ++revision_;
}

const WinNodeVisual* NveWinVisualTree::find(uint32_t id) const noexcept {
  return const_cast<NveWinVisualTree*>(this)->find_mut(id);
}

WinNodeVisual* NveWinVisualTree::find_mut(uint32_t id) noexcept {
  Adapter::Handle* h = tree_.find(id);
  return h != nullptr ? h->get() : nullptr;
}

std::span<const uint8_t> NveWinVisualTree::resource(uint32_t id, host::Key64 kind) const noexcept {
  if (scene_ == nullptr || id == 0u) return {};
  const auto res = scene_->resource(id);
  return res && res->kind == kind ? res->bytes : std::span<const uint8_t>{};
}

void NveWinVisualTree::resort(std::vector<uint32_t>& paint_order, std::span<const uint32_t> children) const {
  paint_order.assign(children.begin(), children.end());
  const auto z = [this](uint32_t id) {
    const WinNodeVisual* v = find(id);
    return v != nullptr ? v->visual.z_index : 0;
  };
  const auto by_z = [&z](uint32_t a, uint32_t b) { return z(a) < z(b); };
  if (!std::is_sorted(paint_order.begin(), paint_order.end(), by_z)) {
    std::stable_sort(paint_order.begin(), paint_order.end(), by_z);
  }
}

void NveWinVisualTree::apply_scroll_offsets(const host::SceneReader& scene) {
  bool changed = false;
  const auto apply = [&](WinNodeVisual& v, const NveScrollOffset& s) {
    const float x = std::isfinite(s.x) ? s.x : 0.0f, y = std::isfinite(s.y) ? s.y : 0.0f;
    if (v.scroll_x == x && v.scroll_y == y) return;
    v.scroll_x = x;
    v.scroll_y = y;
    damage_ = damage_.unite(v.bounds);  // the scrolled content is clipped to the container
    touch_descendants(v);               // ... and their bounds moved with it
    changed = true;
  };
  for (const uint32_t id : scrolled_) {  // dropped offsets read {0, 0}
    if (WinNodeVisual* v = find_mut(id)) apply(*v, scene.scroll_offset(id));
  }
  scrolled_.clear();
  for (const NveScrollOffset& s : scene.scroll_offsets()) {
    if (WinNodeVisual* v = find_mut(s.node_id)) {
      apply(*v, s);
      scrolled_.push_back(s.node_id);
    }
  }
  if (changed) ++revision_;
}

void NveWinVisualTree::set_scroll_offset(uint32_t id, float x, float y) {
  WinNodeVisual* v = find_mut(id);
  if (v == nullptr || (v->scroll_x == x && v->scroll_y == y)) return;
  v->scroll_x = x;
  v->scroll_y = y;
  if (std::find(scrolled_.begin(), scrolled_.end(), id) == scrolled_.end()) scrolled_.push_back(id);
  damage_ = damage_.unite(v->bounds);
  touch_descendants(*v);
  settle_damage();  // outside a sync: the bounds are refreshed now
  ++revision_;
}

void NveWinVisualTree::touch(WinNodeVisual& v) {
  if (v.touched_pass == touch_pass_) return;
  v.touched_pass = touch_pass_;
  touched_.push_back(v.id);
}

void NveWinVisualTree::touch_descendants(WinNodeVisual& v) {
  if (v.subtree_pass == touch_pass_) return;
  v.subtree_pass = touch_pass_;
  subtree_.assign(v.children.begin(), v.children.end());
  while (!subtree_.empty()) {
    const uint32_t id = subtree_.back();
    subtree_.pop_back();
    WinNodeVisual* c = find_mut(id);
    if (c == nullptr) continue;
    touch(*c);
    if (c->subtree_pass == touch_pass_) continue;  // an ancestor moved too: already queued
    c->subtree_pass = touch_pass_;
    subtree_.insert(subtree_.end(), c->children.begin(), c->children.end());
  }
}

void NveWinVisualTree::settle_damage() {
  for (const uint32_t id : touched_) {
    WinNodeVisual* v = find_mut(id);
    const auto f = v != nullptr ? frame_of(id) : std::nullopt;
    if (!f) continue;
    const Rect now = f->rect.inflate(v->shadow_reach);
    damage_ = damage_.unite(v->bounds).unite(now);
    v->bounds = now;
  }
  touched_.clear();
  ++touch_pass_;
}

Rect NveWinVisualTree::take_damage() noexcept {
  const Rect out = full_damage_ ? root_rect_.unite(damage_) : damage_;
  damage_ = Rect{};
  full_damage_ = false;
  return out;
}

std::optional<PaintFrame> NveWinVisualTree::frame_of(uint32_t id) const {
  const WinNodeVisual* chain[kMaxDepth];
  uint32_t depth = 0u;
  for (const WinNodeVisual* n = find(id); n != nullptr && depth < kMaxDepth; n = parent_in_layer(n)) {
    chain[depth++] = n;
  }
  if (depth == 0u) return std::nullopt;
  PaintFrame f{root_rect_, {}, false, true, 1.0f};
  float sx = 0.0f, sy = 0.0f;
  bool clips = false;
  if (const NveOverlayItem* ov = chain[depth - 1u]->is_top_layer ? top_layer().find(chain[depth - 1u]->id) : nullptr) {
    const WinNodeVisual& root_ov = *chain[--depth];
    f.rect = Rect::of(*ov);
    f.clipped = false;
    f.visible = !root_ov.display_none && root_ov.visual.visibility != NVE_VISIBILITY_HIDDEN;
    f.opacity = root_ov.visual.opacity;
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

const WinNodeVisual* NveWinVisualTree::hit_test(float x, float y) const {
  struct Hit {
    float x, y;
    const WinNodeVisual* top = nullptr;
    bool enter(const WinNodeVisual& n, const PaintFrame& f) {
      if (f.hit(x, y)) top = &n;
      return !n.clips() || f.rect.contains(x, y);  // nothing under a clip outside its box is hit
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
  };
  const auto overlays = top_layer().overlays();
  for (size_t i = overlays.size(); i-- > 0u;) {
    Hit ov_hit{x, y};
    walk_overlay(overlays[i], ov_hit);
    if (ov_hit.top != nullptr) return ov_hit.top;
    if (host::TopLayerPolicy::contains(overlays[i], x, y) || host::overlay_blocks_input(overlays[i])) return nullptr;
  }
  Hit hit{x, y};
  walk(hit);
  return hit.top;
}

std::pair<float, float> NveWinVisualTree::content_size(const WinNodeVisual& node) const {
  float w = node.local.width, h = node.local.height;
  for (const uint32_t id : node.children) {
    if (const WinNodeVisual* c = find(id)) {
      w = std::max(w, c->local.right());
      h = std::max(h, c->local.bottom());
    }
  }
  return {w, h};
}

// --- RetainedTree adapter --------------------------------------------------------------------

void NveWinVisualTree::Adapter::begin_sync(const host::SceneReader& scene, bool) {
  tree->components_.bind(scene);
}

uint16_t NveWinVisualTree::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                           uint32_t index) const noexcept {
  const NveNodeRow* row = scene.row(index);
  if (row != nullptr) {
    if (auto* native = tree->components_.native_for_slot(row->primary_slot)) {
      return native->subtag(scene, tables, index);
    }
  }
  return tables.text_input.has(index) ? 1u : 0u;
}

bool NveWinVisualTree::Adapter::recreates_on_tag_change(uint32_t old_tag, uint32_t new_tag) const noexcept {
  return tree->components_.recreates_on_tag_change(old_tag, new_tag);
}

bool NveWinVisualTree::Adapter::handles_slot_batch(uint8_t primary_slot) const noexcept {
  return tree->components_.handles_slot_batch(primary_slot);
}

void NveWinVisualTree::Adapter::mount_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                            uint8_t primary_slot, std::span<host::MountItem<Handle>> items) {
  auto* native = tree->components_.native_for_slot(primary_slot);
  if (native == nullptr || items.empty()) return;
  std::vector<WinNativeViewHandle> handles(items.size());
  std::vector<host::MountItem<WinNativeViewHandle>> sub;
  sub.reserve(items.size());
  for (size_t i = 0u; i < items.size(); ++i) {
    sub.push_back(host::MountItem<WinNativeViewHandle>{items[i].id, items[i].index, items[i].tag, &handles[i]});
  }
  WinNativeSyncContext ctx{};
  native->mount_batch(ctx, scene, tables, sub);
  for (size_t i = 0u; i < items.size(); ++i) {
    auto v = std::make_unique<WinNodeVisual>();
    v->id = items[i].id;
    v->primary_slot = primary_slot;
    v->native_view = handles[i];
    ++tree->created_;
    *items[i].handle = std::move(v);
    sync_node_chrome(scene, tables, *items[i].handle, items[i].index);
  }
}

void NveWinVisualTree::Adapter::unmount_batch(uint8_t primary_slot, std::span<host::UnmountItem<Handle>> items) {
  auto* native = tree->components_.native_for_slot(primary_slot);
  std::vector<host::UnmountItem<WinNativeViewHandle>> sub;
  sub.reserve(items.size());
  for (auto& it : items) {
    if (it.handle == nullptr) continue;
    sub.push_back(host::UnmountItem<WinNativeViewHandle>{it.id, it.index, it.tag, it.handle->native_view});
    destroy(it.id, it.handle);
  }
  if (native != nullptr && !sub.empty()) {
    WinNativeSyncContext ctx{};
    native->unmount_batch(ctx, sub);
  }
}

void NveWinVisualTree::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables,
                                                 Handle& view, uint32_t index) {
  if (!view) return;
  const host::NodeData node = host::read_node(scene, tables, index, {});
  update(view, node);
}

bool NveWinVisualTree::Adapter::wants_table_prepare(uint8_t slot) const noexcept {
  return tree->components_.wants_table_prepare(slot);
}

void NveWinVisualTree::Adapter::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                              const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                              std::span<const uint32_t> detached_owners,
                                              std::span<const uint32_t> resource_dirty_owners,
                                              host::ResourceBinder& binder) {
  const host::ResourceLookup resources = host::ResourceLookup::from_guard(tree->scene_);
  const host::PaintInvalidator inv{
      [](void* ctx, uint32_t nid) noexcept { static_cast<NveWinVisualTree*>(ctx)->invalidate_node_paint(nid); },
      tree,
  };
  tree->components_.prepare_table(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                                  resources, inv);
}

bool NveWinVisualTree::Adapter::wants_table_sync(uint8_t slot) const noexcept {
  return tree->components_.wants_table_sync(slot);
}

void NveWinVisualTree::Adapter::sync_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                           const host::TableReader& table,
                                           std::span<const host::SyncItem<Handle>> items,
                                           std::span<const uint32_t> detached_owners) {
  auto* native = tree->components_.native_for_slot(static_cast<uint8_t>(table.slot()));
  if (native == nullptr) return;
  std::vector<host::SyncItem<WinNativeViewHandle>> sub;
  sub.reserve(items.size());
  for (const auto& it : items) {
    if (it.handle != nullptr && *it.handle != nullptr) {
      sub.push_back(host::SyncItem<WinNativeViewHandle>{it.id, it.index, it.tag, &(*it.handle)->native_view});
    }
  }
  WinNativeSyncContext ctx{};
  native->sync_batch(ctx, scene, tables, table, sub, detached_owners);
}

NveWinVisualTree::Adapter::Handle NveWinVisualTree::Adapter::create(const host::NodeData& node) {
  auto v = std::make_unique<WinNodeVisual>();
  v->id = node.id;
  v->kind = node.kind;
  if (v->kind == host::NodeKind::TextInput) tree->text_inputs_.push_back(node.id);
  ++tree->created_;
  return v;
}

void NveWinVisualTree::Adapter::update(Handle& handle, const host::NodeData& node) {
  WinNodeVisual& v = *handle;
  ++tree->updated_;
  ++tree->revision_;
  tree->touch(v);
  if (v.synced && v.visual.z_index != node.visual.z_index) tree->resort_.push_back(node.parent);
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
  // Descendants move with a container's origin (or its new parent); their cached damage bounds
  // must follow.
  if (reparented || (v.synced && (local.x != v.local.x || local.y != v.local.y))) tree->touch_descendants(v);
  v.local = local;
  v.content = rect_of(node.content);
  // Resources are re-read when their id changed or the frame republished them (same id, new bytes).
  if (tree->reread(v, v.shadows_res, node.visual.box_shadows)) {
    v.shadows_res = node.visual.box_shadows;
    auto decoded = host::decode_box_shadows(tree->resource(node.visual.box_shadows, host::kBoxShadowsKind));
    v.shadows = decoded ? std::move(*decoded) : std::vector<host::BoxShadow>{};
    v.shadow_reach = shadow_reach(v.shadows);
  }
  v.visual = node.visual;
  v.text_style = TextPaint::from(node.text_style);
  v.text.assign(node.text);
  v.text_runs.clear();
  if (node.paragraph.has_value() && node.paragraph->runs != nullptr &&
      (node.paragraph->run_count > 1u ||
       (node.paragraph->run_count == 1u &&
        ((node.paragraph->runs[0].run_flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u ||
         (node.paragraph->runs[0].background >> 24u) != 0u)))) {
    const NveTextParagraphView& pv = *node.paragraph;
    v.text_runs.reserve(pv.run_count);
    for (uint32_t i = 0u; i < pv.run_count; ++i) {
      const NveTextRun& r = pv.runs[i];
      v.text_runs.push_back(WinTextRun{r.text_off, r.text_len, r.color, r.background, r.font_size, r.letter_spacing,
                                       r.font_weight, r.font_style, r.text_decoration, r.run_flags,
                                       std::string(host::run_font_family_view(pv, r))});
    }
  }
  v.kind = node.kind;
  if (const NveNodeRow* row = tree->scene_ != nullptr ? tree->scene_->reader().row(node.index) : nullptr) {
    v.primary_slot = row->primary_slot;
    v.active_paint = tree->components_.active_paint_mask(*row);
  } else {
    v.primary_slot = 0u;
    v.active_paint = {};
  }
  if (v.kind == host::NodeKind::Image) {
    v.image_fit = node.image.fit;
    if (tree->reread(v, v.image_res, node.image.src)) {
      v.image_res = node.image.src;
      const auto src = host::decode_image_src(tree->resource(node.image.src, host::kImageSrcKind));
      v.image = src ? WinImageSource::from(*src) : WinImageSource{};
    }
  }
  if (v.kind == host::NodeKind::TextInput) {
    const bool secure = node.input.secure || node.input.input_kind == NVE_INPUT_KIND_PASSWORD;
    v.input = WinTextInput{node.input.events,
                           std::string(node.input.value),
                           std::string(node.input.placeholder),
                           node.input.multiline && !secure,  // a password field is single-line
                           secure,
                           node.input.read_only,
                           node.input.input_kind,
                           node.input.max_length};
  }
  v.has_scroll = node.has_scroll;
  v.scroll = node.scroll;
  v.interaction = node.interaction;
  v.drag_events = node.drag_drop.events;
  v.draggable = node.drag_drop.draggable;
  v.drag_accept = node.drag_drop.accept;
  v.drop_effect = node.drag_drop.drop_effect;
  v.layout_events = node.layout_events;
  v.href.assign(node.href);
  v.synced = true;
}

void NveWinVisualTree::Adapter::move(Handle& handle, const host::NodeGeometry& node) {
  WinNodeVisual& v = *handle;
  const Rect local = rect_of(node.local);
  if (local.x != v.local.x || local.y != v.local.y) tree->touch_descendants(v);  // they move with it
  v.local = local;
  v.content = rect_of(node.content);
  tree->touch(v);
  ++tree->revision_;
}

void NveWinVisualTree::Adapter::update_root(const host::NodeData& node) {
  tree->root_id_ = node.id;
  tree->root_background_ = node.visual.background;
  tree->root_rect_ = rect_of(node.rect);
  tree->full_damage_ = true;
  ++tree->revision_;
}

void NveWinVisualTree::Adapter::destroy(uint32_t id, Handle& handle) {
  if (handle != nullptr) {
    if (handle->kind == host::NodeKind::TextInput) std::erase(tree->text_inputs_, id);
    tree->damage_ = tree->damage_.unite(handle->bounds);
  }
  handle.reset();
  ++tree->destroyed_;
  ++tree->revision_;
}

void NveWinVisualTree::Adapter::set_children(const host::NodeGeometry&, Handle* parent_view,
                                             std::span<Handle* const> kids) {
  std::vector<uint32_t>& out = parent_view != nullptr ? (*parent_view)->children : tree->root_children_;
  out.clear();
  for (Handle* kid : kids) out.push_back((*kid)->id);
  if (parent_view != nullptr) {
    tree->resort((*parent_view)->paint_order, out);
    tree->touch(**parent_view);  // reordered children repaint inside the parent
  } else {
    tree->resort(tree->root_paint_order_, out);
    tree->full_damage_ = true;
  }
  ++tree->revision_;
}

void NveWinVisualTree::Adapter::set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries) {
  // Overlay geometry and flags live in `top_layer()`; only the hoisted-root flag is per view.
  for (const uint32_t id : tree->open_top_layers_) {
    if (WinNodeVisual* v = tree->find_mut(id)) v->is_top_layer = false;
  }
  tree->open_top_layers_.clear();
  for (const auto& e : entries) {
    if (e.handle == nullptr || !(*e.handle)) continue;
    (*e.handle)->is_top_layer = true;
    tree->open_top_layers_.push_back(e.item.node_id);
  }
  tree->full_damage_ = true;
  ++tree->revision_;
}

}  // namespace nve::win
