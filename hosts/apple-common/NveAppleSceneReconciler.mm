#import "NveAppleSceneReconciler.h"
#import "NveAppleCanvasView.h"
#import "NveAppleSvgView.h"
#import "NveAppleImageDecoder.h"
#import "NveAppleComponentHost.h"
#import "NveAppleSceneNodes.h"
#import "NveAppleTablePluginRegistry.h"
#import "NveAppleTopLayer.h"

#include <nve/canvas/canvas.hpp>
#include <nve/host/core_resources.hpp>
#include <nve/host/retained_tree.hpp>

#include <algorithm>
#include <exception>
#include <memory>
#include <unordered_map>
#include <unordered_set>
#include <vector>

using nve::apple::NodeKind;
using nve::apple::NodeView;
using nve::apple::TablePlugin;
using nve::apple::TablePluginContext;
using nve::host::NodeData;
using nve::host::NodeGeometry;

@interface NveAppleSceneReconciler ()
- (BOOL)_deliverImage:(nullable NvePlatformImage *)image
            forNodeId:(uint32_t)nodeId
                 view:(NvePlatformView *)view
                epoch:(uint32_t)epoch
             resource:(uint32_t)resource
                  seq:(uint64_t)seq;
@end

namespace {

/// Decoded inline (`EncodedBytes`) images kept across syncs; past this many distinct resources the
/// cache restarts instead of growing without bound.
constexpr size_t kInlineImageCacheLimit = 256u;

CGRect cg_rect(const NveLayoutRect &r) { return CGRectMake(r.x, r.y, r.width, r.height); }

/// One realized node.
struct AppleView {
  NvePlatformView *view = nil;
  NodeKind kind = NodeKind::Container;
  uint32_t node_id = 0u;
  int32_t z_index = 0;
  /// Decoded `nve.image` source, resource id, resize metadata, and async request fence.
  id image = nil;
  uint32_t image_resource = 0u;
  uint32_t image_epoch = 0u;
  uint64_t image_request_seq = 0u;
  nve::apple::ImageResizeMode image_fit = nve::apple::ImageResizeMode::Cover;
  float image_border_radius = 0.0f;
  /// CSS `border-radius`, re-clamped to the frame on every resize (`apply_corner_radius`).
  float border_radius = 0.0f;
  /// Last `nve.canvas` draw-list resource id and generation applied to `NveAppleCanvasView`.
  uint32_t canvas_draw_list = 0u;
  uint32_t canvas_generation = 0u;
  /// Last `nve.svg` picture resource id applied to `NveAppleSvgView`.
  uint32_t svg_picture = 0u;
  /// Plugin instance that created `view` (`nullptr` for built-in core/canvas views).
  std::shared_ptr<TablePlugin> plugin;
  /// Queued for one content-size pass in `finish_sync` (scroll views only).
  bool scroll_queued = false;
  /// Last runtime scroll offset pushed to this view and `requested_scroll_seq` gating state.
  bool has_applied_scroll = false;
  float last_applied_scroll_x = 0.0f;
  float last_applied_scroll_y = 0.0f;
  uint32_t last_requested_scroll_seq = 0u;
  bool scroll_seek_pending = false;
};

/// `RetainedTree` adapter over the UIKit / AppKit view adapter: frames are parent-relative
/// (`NodeGeometry::local`), children follow scene order stably sorted by `z_index` (children the
/// scene no longer lists leave their container), scroll content spans the container and its
/// children, and images are re-decoded only when their resource id or bytes changed
/// (`resource_unchanged`); inline images are decoded once per resource and shared by every node
/// reading it. Re-sorts after a `z_index` change and scroll content sizing are deduplicated per
/// container during a sync and run once in `finish_sync`, followed by exact-once dispatch of
/// `scene.commands()` to registered `TablePlugin` views.
struct NveAppleAdapter {
  using Handle = AppleView;

  __weak id<NveAppleComponentViewAdapter> views;
  __weak NveAppleComponentHost *host;
  __weak NveAppleSceneReconciler *reconciler;
  NveAppleResourceProvider resources;
  nve::host::RetainedTree<NveAppleAdapter> *tree = nullptr;
  /// The scene being synced (set for the duration of `RetainedTree::sync`).
  const nve::host::SceneReader *scene = nullptr;
  /// `nve.canvas` module table bound for the duration of the active sync.
  nve::canvas::CanvasTable canvas;
  /// `nve.svg` module table bound for the duration of the active sync.
  nve::svg::SvgTable svg;
  nve::apple::TablePluginRegistry plugins;
  /// Last `(scene_epoch, frame_id)` whose `scene.commands()` were dispatched (exact-once guard).
  bool commands_synced = false;
  uint32_t last_command_epoch = 0u;
  uint64_t last_command_frame = 0u;
  /// Node id of every realized view.
  std::unordered_map<const void *, uint32_t> ids;
  /// Decoded tiny inline image of every resource id read since the last eviction (`begin_sync`).
  std::unordered_map<uint32_t, id> inline_images;
  /// Larger inline `EncodedBytes`: bounded, deduplicated, fenced decodes (trimmed with every cache).
  std::shared_ptr<nve::apple::AppleImageCache> encoded_images =
      std::make_shared<nve::apple::AppleImageCache>(64u, 32u * 1024u * 1024u);
  /// Containers whose realized subviews need a z-order pass, and scroll views (node ids) whose
  /// content size needs re-measuring: collected during a sync, flushed once in `finish_sync`.
  NSMutableSet<NvePlatformView *> *restack = [NSMutableSet set];
  std::vector<uint32_t> scroll_queue;
  std::vector<uint32_t> scrolled_nodes;
  std::vector<uint32_t> pending_scroll_seeks;
  /// Scratch: the realized children `set_children` keeps, and views stacked by `order`.
  std::unordered_set<const void *> keep;
  std::vector<NvePlatformView *> stack;
  /// Content and top-layer roots inside `[views nveHostRootView]`; `top_views[i]` scratch: the view
  /// of open overlay `i` (nil: not realized).
  nve::apple::TopLayerHost top_layer;
  std::vector<NvePlatformView *> top_views;

  void ensure_containers() { top_layer.ensure([views nveHostRootView]); }

  void register_plugin(std::shared_ptr<TablePlugin> plugin) {
    if (plugins.add(std::move(plugin)) && tree != nullptr) tree->force_resync();
  }

  void begin_sync(const nve::host::SceneReader &s, bool incremental) {
    ensure_containers();
    scene = &s;
    canvas.bind(s);
    svg.bind(s);
    for (const auto &entry : plugins.entries()) entry.plugin->bind(s);
    if (!incremental) {
      inline_images.clear();  // a new epoch or frame gap: ids may name other bytes now
      return;
    }
    for (const uint32_t id : s.dirty_resources()) inline_images.erase(id);
  }

  void finish_sync() {
    for (NvePlatformView *container in restack) restack_managed(container);
    [restack removeAllObjects];
    for (const uint32_t id : scroll_queue) {
      if (AppleView *h = tree->find(id)) {
        h->scroll_queued = false;
        size_scroll(*h);
      }
    }
    scroll_queue.clear();

    const nve::host::SceneReader *active_scene = scene;
    if (active_scene != nullptr &&
        [views respondsToSelector:@selector(nveUpdateScrollView:contentOffset:explicitSeek:)]) {
      std::unordered_set<uint32_t> visited;
      std::vector<uint32_t> next_scrolled;
      auto sync_scroll_offset = [&](uint32_t nid) {
        if (!visited.insert(nid).second) return;
        AppleView *h = tree->find(nid);
        if (h == nullptr || h->kind != NodeKind::Scroll) return;
        const NveScrollOffset off = active_scene->scroll_offset(nid);
        if (off.x != 0.0f || off.y != 0.0f) next_scrolled.push_back(nid);
        const bool explicit_seek = h->scroll_seek_pending;
        h->scroll_seek_pending = false;
        const bool offset_changed = !h->has_applied_scroll ||
                                    std::abs(off.x - h->last_applied_scroll_x) > 0.5f ||
                                    std::abs(off.y - h->last_applied_scroll_y) > 0.5f;
        if (explicit_seek || offset_changed) {
          h->has_applied_scroll = true;
          h->last_applied_scroll_x = off.x;
          h->last_applied_scroll_y = off.y;
          [views nveUpdateScrollView:h->view
                       contentOffset:CGPointMake(off.x, off.y)
                        explicitSeek:(explicit_seek ? YES : NO)];
        }
      };
      for (const uint32_t nid : pending_scroll_seeks) sync_scroll_offset(nid);
      pending_scroll_seeks.clear();
      for (const uint32_t prev_id : scrolled_nodes) sync_scroll_offset(prev_id);
      for (const NveScrollOffset &off : active_scene->scroll_offsets()) {
        sync_scroll_offset(off.node_id);
      }
      scrolled_nodes = std::move(next_scrolled);
    } else {
      pending_scroll_seeks.clear();
    }
    scene = nullptr;
    if (active_scene != nullptr && std::uncaught_exceptions() == 0 &&
        (!commands_synced || last_command_epoch != active_scene->scene_epoch() ||
         last_command_frame != active_scene->frame_id())) {
      commands_synced = true;
      last_command_epoch = active_scene->scene_epoch();
      last_command_frame = active_scene->frame_id();
      if (!plugins.empty()) {
        NveAppleComponentHost *strongHost = host;
        for (const NveTableCommand &cmd : active_scene->commands()) {
          AppleView *h = tree->find(cmd.node);
          if (h == nullptr || h->plugin == nullptr) continue;
          const uint64_t cmd_table =
              nve::host::Key64::from_halves(cmd.table_key_lo, cmd.table_key_hi).value;
          if (h->plugin->table_key() != cmd_table) continue;
          const TablePluginContext ctx{
              active_scene,
              nullptr,
              nullptr,
              strongHost,
              resources,
              cmd.node,
              nve::host::node_index(cmd.node),
          };
          (void)h->plugin->handle_command(h->view, cmd.op, active_scene->command_payload(cmd), ctx);
        }
      }
    }
  }

  uint32_t module_resource(const NodeData &n) const noexcept {
    if (const nve::apple::RegisteredPlugin *p = plugins.match(n.index)) {
      return p->plugin->resource_id(n.index);
    }
    if (canvas.has(n.index)) return canvas.at(n.index).draw_list;
    return svg.has(n.index) ? svg.at(n.index).picture : 0u;
  }

  uint32_t tag(const NodeData &n) noexcept {
    if (const nve::apple::RegisteredPlugin *p = plugins.match(n.index)) {
      return (static_cast<uint32_t>(p->tag_id) << 16u) |
             static_cast<uint32_t>(p->plugin->subtag(n.index));
    }
    // AppKit realizes secure inputs as `NSSecureTextField`, UIKit realizes multiline inputs as
    // `UITextView` vs `UITextField`, and UIKit realizes selectable non-editable text
    // (`user-select: text | all`) as a read-only `UITextView` vs `UILabel`: toggling any recreates
    // the native view cleanly.
    const NodeKind kind = nve::apple::node_kind(n, module_kind(n));
    const bool selectable_text =
        (kind == NodeKind::Text) &&
        (n.text_style.user_select == NVE_USER_SELECT_TEXT || n.text_style.user_select == NVE_USER_SELECT_ALL);
    return static_cast<uint32_t>(kind) |
           (n.input.secure ? 0x100u : 0u) |
           (n.input.multiline ? 0x200u : 0u) |
           (selectable_text ? 0x400u : 0u);
  }

  Handle create(const NodeData &n) {
    if (const nve::apple::RegisteredPlugin *p = plugins.match(n.index)) {
      const NodeView v = nve::apple::node_view(n);
      const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index};
      AppleView h;
      h.view = p->plugin->create_view(ctx) ?: [[NvePlatformView alloc] initWithFrame:CGRectZero];
      h.kind = NodeKind::Container;
      h.node_id = n.id;
      h.plugin = p->plugin;
      ids[(__bridge const void *)h.view] = n.id;
      return h;
    }
    const NodeView v = nve::apple::node_view(n, module_rows(n));
    AppleView h;
    h.view = [views nveCreateNativeViewForNode:v] ?: [[NvePlatformView alloc] initWithFrame:CGRectZero];
    h.kind = v.kind;
    h.node_id = n.id;
    ids[(__bridge const void *)h.view] = n.id;
    return h;
  }

  void update(Handle &h, const NodeData &n) {
    if (h.plugin != nullptr) {
      const NodeView v = nve::apple::node_view(n);
#if TARGET_OS_OSX
      h.view.wantsLayer = YES;
#endif
      // Apply shared layer style & accessibility directly, bypassing `[views nveUpdateNativeView:]`
      // so UIKit does not overwrite `userInteractionEnabled` on interactive plugin views (`WKWebView`, etc.).
      h.border_radius = v.style.border_radius;
      nve::apple::apply_common_layer_style(h.view.layer, v.style, v.frame.size);
      nve::apple::apply_node_accessibility(h.view, v.kind, v.semantics);
      const TablePluginContext ctx{scene, &n, &v, host, resources, n.id, n.index};
      h.plugin->update_view(h.view, ctx);
      const bool restacked = h.z_index != v.style.z_index;
      h.z_index = v.style.z_index;
      place(h, n);
      if (restacked && h.view.superview != nil) [restack addObject:h.view.superview];
      return;
    }
    const NodeView v = nve::apple::node_view(n, module_rows(n));
    if (v.image_resource == 0u) {
      h.image = nil;
      h.image_request_seq += 1u;
    } else if (h.image == nil || !tree->resource_unchanged(*scene, v.image_resource, h.image_resource)) {
      h.image_fit = v.image_fit;
      h.image_border_radius = v.style.border_radius;
      h.image_epoch = scene->scene_epoch();
      h.image_resource = v.image_resource;
      h.image = image_for(h, v);  // nil or placeholder while off-main thumbnail decodes
    }
    h.image_resource = v.image_resource;
    if (h.kind == NodeKind::Scroll) {
      if (v.scroll_requested_seq == 0u) {
        h.last_requested_scroll_seq = 0u;
      } else if (v.scroll_requested_seq != h.last_requested_scroll_seq) {
        h.last_requested_scroll_seq = v.scroll_requested_seq;
        h.scroll_seek_pending = true;
        pending_scroll_seeks.push_back(h.node_id);
      }
    }
    [views nveUpdateNativeView:h.view forNode:v image:h.image];
    if ([h.view isKindOfClass:[NveAppleSvgView class]]) {
      NveAppleSvgView *svgView = (NveAppleSvgView *)h.view;
      [svgView setTintRgba:v.svg_tint.value_or(0u) hasTint:v.svg_tint.has_value()];
      if (v.svg_picture == 0u) {
        [svgView setDrawListBytes:nil];
        h.svg_picture = 0u;
      } else if (!tree->resource_unchanged(*scene, v.svg_picture, h.svg_picture) || !svgView.hasDrawList) {
        [svgView setDrawListBytes:resources ? resources(v.svg_picture, nve::svg::kSvgPictureKind.value) : nil];
        h.svg_picture = v.svg_picture;
      }
    } else if ([h.view isKindOfClass:[NveAppleCanvasView class]]) {
      NveAppleCanvasView *canvasView = (NveAppleCanvasView *)h.view;
      if (v.canvas_draw_list == 0u) {
        [canvasView setDrawListBytes:nil];
        h.canvas_draw_list = 0u;
      } else if (!tree->resource_unchanged(*scene, v.canvas_draw_list, h.canvas_draw_list) ||
                 h.canvas_generation != v.canvas_generation || !canvasView.hasDrawList) {
        NSData *bytes = resources ? resources(v.canvas_draw_list, nve::canvas::kDrawListKind.value) : nil;
        [canvasView setDrawListBytes:bytes];
        h.canvas_draw_list = v.canvas_draw_list;
      }
      h.canvas_generation = v.canvas_generation;
    }
    const bool restacked = h.z_index != v.style.z_index;
    h.z_index = v.style.z_index;
    h.border_radius = v.style.border_radius;
    place(h, n);
    if (restacked && h.view.superview != nil) [restack addObject:h.view.superview];
  }

  void move(Handle &h, const NodeGeometry &g) { place(h, g); }

  void update_root(const NodeData &n) {
    NvePlatformView *root = [views nveHostRootView];
#if TARGET_OS_OSX
    root.wantsLayer = YES;
#endif
    nve::apple::apply_common_layer_style(root.layer, nve::apple::node_view(n).style, root.bounds.size);
  }

  void destroy(uint32_t node_id, Handle &h) {
    if (h.plugin != nullptr) {
      h.plugin->destroy_view(h.view, node_id);
    } else {
      id<NveAppleComponentViewAdapter> adapter = views;
      if ([adapter respondsToSelector:@selector(nveWillDestroyNativeView:forNodeId:)]) {
        [adapter nveWillDestroyNativeView:h.view forNodeId:node_id];
      }
    }
    h.image_request_seq += 1u;
    ids.erase((__bridge const void *)h.view);
    [h.view removeFromSuperview];
    h = AppleView{};
  }

  void set_children(const NodeGeometry &, Handle *parent, std::span<Handle *const> kids) {
    if (parent == nullptr) ensure_containers();
    NvePlatformView *container =
        parent != nullptr ? container_of(*parent) : (top_layer.content ?: [views nveHostRootView]);
    std::vector<const AppleView *> sorted(kids.begin(), kids.end());
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const AppleView *a, const AppleView *b) { return a->z_index < b->z_index; });
    // Still-live children the scene detached (or moved under a parent synced later) leave.
    keep.clear();
    for (const AppleView *k : sorted) keep.insert((__bridge const void *)k->view);
    NSMutableArray<NvePlatformView *> *dropped = nil;
    for (NvePlatformView *kv in container.subviews) {
      const void *key = (__bridge const void *)kv;
      if (ids.count(key) == 0u || keep.count(key) != 0u) continue;
      if (dropped == nil) dropped = [NSMutableArray array];
      [dropped addObject:kv];
    }
    for (NvePlatformView *kv in dropped) [kv removeFromSuperview];
    for (const AppleView *k : sorted) {
      if (k->view.superview != container) [container addSubview:k->view];
    }
    order(container, sorted);
    if (parent != nullptr) queue_scroll(*parent);
  }

  /// Open overlays back to front (`entries[i].item == tree->top_layer().overlays()[i]`); focus moves
  /// in / back after the sync (`-[NveAppleComponentHost _settleOverlayFocusFrom:]`).
  void set_top_layers(std::span<const nve::host::TopLayerEntry<AppleView>> entries) {
    ensure_containers();
    top_views.clear();
    for (const auto &e : entries) top_views.push_back(e.handle != nullptr ? e.handle->view : nil);
    top_layer.set(tree->top_layer(), top_views);
  }

 private:
  nve::apple::ModuleRows module_rows(const NodeData &n) const noexcept {
    nve::apple::ModuleRows rows;
    if (canvas.has(n.index)) rows.canvas = canvas.at(n.index);
    if (svg.has(n.index)) rows.svg = svg.at(n.index);
    return rows;
  }

  NodeKind module_kind(const NodeData &n) const noexcept {
    if (canvas.has(n.index)) return NodeKind::Canvas;
    return svg.has(n.index) ? NodeKind::Svg : NodeKind::Container;
  }

  /// Resolves `nve.res.image_src` (URL or `EncodedBytes`) at quantized physical target pixels.
  /// Tiny inline payloads (`<= 4 KiB`) and cached buckets return immediately; large sources decode
  /// off-main via `CGImageSourceCreateThumbnailAtIndex` fenced by `__weak` view + `(epoch, seq)`.
  id image_for(AppleView &h, const NodeView &v) {
    const uint32_t resource = v.image_resource;
    if (const auto hit = inline_images.find(resource); hit != inline_images.end()) return hit->second;
    if (!resources) return nil;
    NSData *bytes = resources(resource, nve::host::kImageSrcKind.value);
    if (bytes == nil || bytes.length == 0u) return nil;
    const std::span<const uint8_t> raw(static_cast<const uint8_t *>(bytes.bytes), bytes.length);
    const std::optional<nve::host::ImageSource> src = nve::host::decode_image_src(raw);
    if (!src) return nil;

    const CGFloat scale = nve::apple::backing_scale(h.view);
    const CGSize targetPx = CGSizeMake(
        std::max<CGFloat>(0.0, v.frame.size.width * scale),
        std::max<CGFloat>(0.0, v.frame.size.height * scale));
    const uint64_t reqSeq = ++h.image_request_seq;
    const uint32_t reqNodeId = h.node_id;
    const uint32_t reqEpoch = h.image_epoch;
    __weak NveAppleSceneReconciler *weakRec = reconciler;
    __weak NvePlatformView *weakView = h.view;
    nve::apple::ImageSink sink = ^BOOL(NvePlatformImage *image) {
      NveAppleSceneReconciler *strongRec = weakRec;
      NvePlatformView *strongView = weakView;
      return strongRec != nil && strongView != nil &&
             [strongRec _deliverImage:image forNodeId:reqNodeId view:strongView epoch:reqEpoch resource:resource seq:reqSeq];
    };
    auto request = std::make_shared<nve::apple::ImageRequest>();
    request->target_px = targetPx;
    request->fit = v.image_fit;
    if (src->is_url()) {
      request->url = src->url;
      return nve::apple::issue_image_request(std::move(request), sink);
    }
    if (src->encoded.empty()) return nil;
    NSData *encData = [NSData dataWithBytes:src->encoded.data() length:src->encoded.size()];
    // Tiny inline bytes stay in `inline_images`; larger ones use the per-reconciler cache.
    if (nve::apple::is_tiny_encoded(encData)) {
      id image = nve::apple::decode_image_data_scaled(encData, targetPx, v.image_fit);
      if (image != nil) {
        if (inline_images.size() >= kInlineImageCacheLimit) inline_images.clear();
        inline_images.emplace(resource, image);
      }
      return image;
    }
    request->encoded = encData;
    request->encoded_key = nve::apple::encoded_bytes_cache_key(src->encoded);
    request->encoded_cache = encoded_images;
    return nve::apple::issue_image_request(std::move(request), sink);
  }

  NvePlatformView *container_of(const AppleView &h) {
    if (h.plugin != nullptr) {
      return h.plugin->child_container(h.view) ?: h.view;
    }
    id<NveAppleComponentViewAdapter> adapter = views;
    if ([adapter respondsToSelector:@selector(nveChildContainerForParentView:)]) {
      return [adapter nveChildContainerForParentView:h.view] ?: h.view;
    }
    return h.view;
  }

  /// Frame relative to the parent's content; a moved / resized child re-sizes its scroll parent.
  void place(AppleView &h, const NodeGeometry &g) {
    const CGRect local = cg_rect(g.local);
    if (!CGRectEqualToRect(h.view.frame, local)) {
      h.view.frame = local;
      nve::apple::apply_corner_radius(h.view.layer, h.border_radius, local.size);
    }
    if (h.kind == NodeKind::TextInput && [h.view conformsToProtocol:@protocol(NveContentBoxView)]) {
      [(id<NveContentBoxView>)h.view setNveContentBox:cg_rect(g.content)];
    }
    queue_scroll(h);
    if (g.parent != 0u) {
      if (AppleView *parent = tree->find(g.parent)) queue_scroll(*parent);
    }
  }

  void queue_scroll(AppleView &h) {
    if (h.kind != NodeKind::Scroll || h.scroll_queued) return;
    h.scroll_queued = true;
    scroll_queue.push_back(h.node_id);
  }

  void size_scroll(AppleView &h) {
    if (h.kind != NodeKind::Scroll) return;
    id<NveAppleComponentViewAdapter> adapter = views;
    if (![adapter respondsToSelector:@selector(nveUpdateScrollView:contentSize:)]) return;
    CGSize content = h.view.frame.size;
    for (NvePlatformView *kv in container_of(h).subviews) {
      if (ids.count((__bridge const void *)kv) == 0u) continue;
      content.width = std::max(content.width, CGRectGetMaxX(kv.frame));
      content.height = std::max(content.height, CGRectGetMaxY(kv.frame));
    }
    [adapter nveUpdateScrollView:h.view contentSize:content];
  }

  /// Re-sorts `container`'s realized subviews by their current `z_index` (stable: equal z keep the
  /// scene order the last `set_children` applied).
  void restack_managed(NvePlatformView *container) {
    std::vector<const AppleView *> sorted;
    for (NvePlatformView *kv in container.subviews) {
      const auto it = ids.find((__bridge const void *)kv);
      if (it == ids.end()) continue;
      if (const AppleView *h = tree->find(it->second)) sorted.push_back(h);
    }
    std::stable_sort(sorted.begin(), sorted.end(),
                     [](const AppleView *a, const AppleView *b) { return a->z_index < b->z_index; });
    order(container, sorted);
  }

  /// Stacks `sorted` bottom to top in `container`, touching UIKit / AppKit only when the
  /// realized subviews are out of order.
  void order(NvePlatformView *container, const std::vector<const AppleView *> &sorted) {
    stack.clear();
    for (const AppleView *h : sorted) stack.push_back(h->view);
    nve::apple::stack_views(container, stack, [this](NvePlatformView *v) { return ids.count((__bridge const void *)v) != 0u; });
  }
};

}  // namespace

@implementation NveAppleSceneReconciler {
  NveAppleAdapter _adapter;
  nve::host::RetainedTree<NveAppleAdapter> _tree;
  nve::host::SceneTables _tables;
}

- (instancetype)initWithAdapter:(id<NveAppleComponentViewAdapter>)adapter resources:(NveAppleResourceProvider)resources {
  if ((self = [super init])) {
    _adapter.views = adapter;
    _adapter.reconciler = self;
    _adapter.resources = [resources copy];
    _adapter.tree = &_tree;
  }
  return self;
}

/// Applies an async `image` if the request is still the view's current one (`nil` only asks);
/// returns whether it is.
- (BOOL)_deliverImage:(nullable NvePlatformImage *)image
            forNodeId:(uint32_t)nodeId
                 view:(NvePlatformView *)view
                epoch:(uint32_t)epoch
             resource:(uint32_t)resource
                  seq:(uint64_t)seq {
  AppleView *h = _tree.find(nodeId);
  if (h == nullptr || h->view != view || h->image_epoch != epoch ||
      h->image_resource != resource || h->image_request_seq != seq) {
    return NO;
  }
  if (image == nil) return YES;
  h->image = image;  // sized per view: never shared through resource-id-keyed `inline_images`
  if ([h->view isKindOfClass:[NvePlatformImageView class]]) {
    NvePlatformImageView *iv = (NvePlatformImageView *)h->view;
    iv.image = image;
    nve::apple::apply_image_resize_mode(iv, h->image_fit, h->image_border_radius);
  }
  return YES;
}

- (nullable NveAppleComponentHost *)componentHost {
  return _adapter.host;
}

- (void)setComponentHost:(nullable NveAppleComponentHost *)componentHost {
  _adapter.host = componentHost;
}

- (NSUInteger)mountedViewCount {
  return _tree.size();
}

- (nullable NvePlatformView *)contentContainerView { return _adapter.top_layer.content; }
- (nullable NveAppleOverlayContainerView *)overlayContainerView { return _adapter.top_layer.overlay; }
- (nve::host::TopLayerPolicy)topLayer { return _tree.top_layer(); }

- (NvePlatformView *)nativeViewForNodeId:(uint32_t)nodeId {
  const AppleView *h = _tree.find(nodeId);
  return h != nullptr ? h->view : nil;
}

- (uint32_t)nodeIdForNativeView:(NvePlatformView *)view {
  const auto it = _adapter.ids.find((__bridge const void *)view);
  return it != _adapter.ids.end() ? it->second : 0u;
}

- (void)clearNativeNodeViews {
  _tree.clear(_adapter);
  _adapter.top_layer.clear();
  _adapter.inline_images.clear();
  _adapter.encoded_images->clear();
  _adapter.commands_synced = false;
  _adapter.last_command_epoch = 0u;
  _adapter.last_command_frame = 0u;
}

- (void)clearInlineImages {
  _adapter.inline_images.clear();
  _adapter.encoded_images->clear();
}

- (void)forceResync {
  _tree.force_resync();
}

- (void)registerTablePlugin:(std::shared_ptr<nve::apple::TablePlugin>)plugin {
  _adapter.register_plugin(std::move(plugin));
}

- (void)syncFromScene:(const nve::host::SceneReader &)scene {
  if (_adapter.views == nil) return;
  const size_t updated = _tree.sync(scene, _tables, _adapter);
  _lastReconciledDirtyCount = static_cast<uint32_t>(updated);
  _lastReconciledMovedCount = static_cast<uint32_t>(_tree.moved());
  _lastReconciledRemovedCount = static_cast<uint32_t>(scene.removed_ids().size());
}

@end
