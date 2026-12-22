// The retained Qt Scene Graph of `NvQtQuickItem` (render thread, GUI thread blocked). Per node:
//
//   NodeSG (QSGTransformNode: position)
//   └ QSGOpacityNode (opacity; 0 hides the subtree)
//     ├ shadow     outer box shadows (texture reaching past the box), when present
//     ├ visual     plain background (QSGSimpleRectNode) or the painted node (texture), when present
//     └ clip parent  QSGClipNode for `overflow` / scroll containers (rounded when needed), else an
//       │            identity QSGTransformNode
//       └ QSGTransformNode (-scroll offset) -> child NodeSGs in paint order (z-index, scene order)
//
// Renderables are retained and updated in place. Every container whose children change after it
// is attached records render state (transform / opacity / clip node, never a plain `QSGNode`): the
// software adaptation seeds nodes added later from their parent's recorded state only
// (docs/UPSTREAM.md). Only records marked dirty on the GUI thread are visited; textures are
// re-uploaded only when the record's GUI-rasterized images (`QuickRaster`) changed: no text,
// font, or blur work happens here (QuickRaster.cpp).
//
// Ownership: the root's index owns every `NodeSG` (none is owned by its scene-graph parent), so
// a wrapper detached from the tree (its record orphaned, or its parent relinked) is never leaked
// and never deleted twice; Qt deleting the root deletes them all.
#include <nv/qt/quick_internal.hpp>

#include <QQuickWindow>
#include <QSGClipNode>
#include <QSGFlatColorMaterial>
#include <QSGGeometry>
#include <QSGOpacityNode>
#include <QSGSimpleRectNode>
#include <QSGSimpleTextureNode>
#include <QSGTexture>
#include <QSGTransformNode>

#include <algorithm>
#include <cmath>
#include <memory>

namespace nv::qt {

namespace {

/// A retained texture quad owning its texture (replaced textures are deleted after the swap).
struct TextureQuad {
  QSGSimpleTextureNode* node = nullptr;
  std::unique_ptr<QSGTexture> texture;
};

}  // namespace

class NodeSG final : public QSGTransformNode {
 public:
  explicit NodeSG(uint32_t node_id) : id(node_id) {
    setFlag(QSGNode::OwnedByParent, false);  // owned by `RootSG::index`
    appendChildNode(opacity);
    opacity->appendChildNode(clip_parent);
    clip_parent->appendChildNode(scroll);
  }

  /// Swaps the clip parent between a `QSGClipNode` and an identity transform, keeping children.
  void set_clipping(bool on) {
    if (on == clipping) return;
    clipping = on;
    clip_parent->removeChildNode(scroll);
    if (fade_overlay.node != nullptr) clip_parent->removeChildNode(fade_overlay.node);
    opacity->removeChildNode(clip_parent);
    delete clip_parent;
    clip_parent = on ? static_cast<QSGNode*>(new QSGClipNode()) : new QSGTransformNode();
    if (foreground.node != nullptr) {
      opacity->insertChildNodeBefore(clip_parent, foreground.node);
    } else {
      opacity->appendChildNode(clip_parent);
    }
    clip_parent->appendChildNode(scroll);
    if (fade_overlay.node != nullptr) clip_parent->appendChildNode(fade_overlay.node);
    clip_size = QSizeF();
    clip_radius = -1.0;
    clip_curve = NV_CORNER_CURVE_CIRCULAR;
    clip_overflow = false;
    clip_shape.clear();
    clip_border_shape.clear();
    clip_border_width = 0.0;
  }

  /// Shows `image` at `rect` in `quad` under `parent` (created before `before`), or removes it when null.
  void set_quad(TextureQuad& quad, QQuickWindow& window, const QImage& image, const QRectF& rect, QSGNode* before,
                QSGNode* parent = nullptr) {
    QSGNode* host = parent != nullptr ? parent : static_cast<QSGNode*>(opacity);
    if (image.isNull()) {
      if (quad.node != nullptr) {
        if (QSGNode* cur = quad.node->parent(); cur != nullptr) cur->removeChildNode(quad.node);
        delete quad.node;
        quad.node = nullptr;
      }
      quad.texture.reset();
      return;
    }
    std::unique_ptr<QSGTexture> texture(window.createTextureFromImage(image));
    if (quad.node == nullptr) {
      quad.node = new QSGSimpleTextureNode();
      quad.node->setFiltering(QSGTexture::Linear);
      quad.node->setTexture(texture.get());
      if (before != nullptr) {
        host->insertChildNodeBefore(quad.node, before);
      } else {
        host->appendChildNode(quad.node);
      }
    } else {
      quad.node->setTexture(texture.get());
    }
    quad.node->setRect(rect);
    quad.texture = std::move(texture);  // the previous texture is no longer referenced
  }

  void set_rect(const QRectF& r, const QColor& color) {
    if (rect == nullptr) {
      rect = new QSGSimpleRectNode(r, color);
      opacity->insertChildNodeBefore(rect, clip_parent);
      return;
    }
    if (rect->rect() != r) rect->setRect(r);
    if (rect->color() != color) rect->setColor(color);
  }
  void drop_rect() {
    if (rect == nullptr) return;
    opacity->removeChildNode(rect);
    delete rect;
    rect = nullptr;
  }

  const uint32_t id;
  QSGOpacityNode* opacity = new QSGOpacityNode();
  TextureQuad shadow;
  TextureQuad painted;
  TextureQuad foreground;    // optional `PaintLayer::Foreground` quad painted after `clip_parent`
  TextureQuad fade_overlay;  // optional scroll fading-edge overlay inside `clip_parent` after `scroll`
  QSGSimpleRectNode* rect = nullptr;
  QSGNode* clip_parent = new QSGTransformNode();
  QSGTransformNode* scroll = new QSGTransformNode();  // children container
  bool clipping = false;
  uint64_t painted_generation = 0u;
  qreal painted_dpr = 0.0;
  QSizeF clip_size;
  qreal clip_radius = -1.0;
  uint8_t clip_curve = NV_CORNER_CURVE_CIRCULAR;
  bool clip_overflow = false;
  std::vector<uint8_t> clip_shape;
  std::vector<uint8_t> clip_border_shape;
  qreal clip_border_width = 0.0;
};

namespace {

/// Root of the item's tree: the ROOT background, then the top-level nodes; indexes every wrapper.
class RootSG final : public QSGNode {
 public:
  RootSG() {
    background->setColor(Qt::transparent);
    appendChildNode(background);
    appendChildNode(container);
    appendChildNode(top_layer_container);
  }
  ~RootSG() override {
    while (QSGNode* c = top_layer_container->firstChild()) top_layer_container->removeChildNode(c);
  }
  QSGSimpleRectNode* background = new QSGSimpleRectNode();
  TextureQuad composite;  // populated only when `root_` captures a blended child subtree
  QSGTransformNode* container = new QSGTransformNode();            // records state (see the file comment)
  QSGTransformNode* top_layer_container = new QSGTransformNode();  // unclipped top-layer scrims & overlays
  uint64_t root_painted_generation = 0u;
  qreal root_painted_dpr = 0.0;
  std::vector<std::unique_ptr<QSGSimpleRectNode>> scrim_nodes;
  QSizeF last_item_size;
  /// Owns every wrapper, attached or not (a deleted wrapper detaches itself and its children).
  std::unordered_map<uint32_t, std::unique_ptr<NodeSG>> index;
};

/// Triangulates a simple polygon (convex or concave) via ear clipping into `DrawTriangles` vertices.
void triangulate_polygon(const QPolygonF& raw, std::vector<QPointF>& out) {
  std::vector<QPointF> poly;
  poly.reserve(static_cast<size_t>(raw.size()));
  for (const QPointF& pt : raw) {
    if (poly.empty() || std::hypot(pt.x() - poly.back().x(), pt.y() - poly.back().y()) > 1e-4) poly.push_back(pt);
  }
  if (poly.size() >= 2u && std::hypot(poly.front().x() - poly.back().x(), poly.front().y() - poly.back().y()) <= 1e-4) {
    poly.pop_back();
  }
  if (poly.size() < 3u) return;
  double area2 = 0.0;
  for (size_t i = 0; i < poly.size(); ++i) {
    const QPointF& a = poly[i];
    const QPointF& b = poly[(i + 1u) % poly.size()];
    area2 += a.x() * b.y() - b.x() * a.y();
  }
  if (std::abs(area2) <= 1e-6) return;
  if (area2 < 0.0) std::reverse(poly.begin(), poly.end());
  const auto cross = [](const QPointF& a, const QPointF& b, const QPointF& c) {
    return (b.x() - a.x()) * (c.y() - a.y()) - (b.y() - a.y()) * (c.x() - a.x());
  };
  const auto in_tri = [&](const QPointF& p, const QPointF& a, const QPointF& b, const QPointF& c) {
    return cross(a, b, p) >= -1e-6 && cross(b, c, p) >= -1e-6 && cross(c, a, p) >= -1e-6;
  };
  size_t guard = poly.size() * poly.size();
  while (poly.size() > 3u && guard-- > 0u) {
    bool clipped = false;
    const size_t n = poly.size();
    for (size_t i = 0; i < n; ++i) {
      const QPointF& a = poly[(i + n - 1u) % n];
      const QPointF& b = poly[i];
      const QPointF& c = poly[(i + 1u) % n];
      if (cross(a, b, c) <= 1e-6) continue;
      bool contains = false;
      for (size_t j = 0; j < n; ++j) {
        if (j == i || j == (i + n - 1u) % n || j == (i + 1u) % n) continue;
        if (in_tri(poly[j], a, b, c)) { contains = true; break; }
      }
      if (!contains) {
        out.push_back(a); out.push_back(b); out.push_back(c);
        poly.erase(poly.begin() + static_cast<ptrdiff_t>(i));
        clipped = true;
        break;
      }
    }
    if (!clipped) break;
  }
  if (poly.size() == 3u) { out.push_back(poly[0]); out.push_back(poly[1]); out.push_back(poly[2]); }
}

/// Arbitrary `QPainterPath` clip geometry as a triangle list (Metal/D3D have no triangle fan).
/// Empty paths produce a 0-vertex `DrawTriangles` geometry so stencil clips fail closed.
QSGGeometry* path_clip_geometry(const QPainterPath& path) {
  std::vector<QPointF> tris;
  const QPainterPath resolved = path.simplified();
  for (const QPolygonF& sub : resolved.toFillPolygons()) triangulate_polygon(sub, tris);
  auto* g = new QSGGeometry(QSGGeometry::defaultAttributes_Point2D(), static_cast<int>(tris.size()));
  g->setDrawingMode(QSGGeometry::DrawTriangles);
  QSGGeometry::Point2D* pts = g->vertexDataAsPoint2D();
  for (size_t i = 0; i < tris.size(); ++i) {
    pts[i].set(static_cast<float>(tris[i].x()), static_cast<float>(tris[i].y()));
  }
  return g;
}

void update_clip(NodeSG& sg, const QuickNodeView& v) {
  const bool has_clip_path = v.paint.visual.has_clip_path();
  const bool has_border_shape = v.clips && v.paint.visual.has_border_shape();
  const bool need_clip = v.clips || has_clip_path;
  sg.set_clipping(need_clip);
  if (!need_clip) return;
  const qreal radius = v.clips && v.paint.clip_rounded ? v.paint.visual.radius : 0.0;
  const uint8_t curve = v.paint.visual.corner_curve;
  const qreal bw = has_border_shape && v.paint.visual.has_border()
                       ? std::min(v.paint.visual.border_width, std::min(v.local.width(), v.local.height()) * 0.5)
                       : 0.0;
  if (sg.clip_size == v.local.size() && sg.clip_radius == radius && sg.clip_curve == curve &&
      sg.clip_overflow == v.clips && sg.clip_shape == v.paint.visual.clip_path_bytes &&
      sg.clip_border_shape == v.paint.visual.border_shape_bytes && sg.clip_border_width == bw) {
    return;
  }
  sg.clip_size = v.local.size();
  sg.clip_radius = radius;
  sg.clip_curve = curve;
  sg.clip_overflow = v.clips;
  if (sg.clip_shape != v.paint.visual.clip_path_bytes) {
    sg.clip_shape.assign(v.paint.visual.clip_path_bytes.begin(), v.paint.visual.clip_path_bytes.end());
  }
  if (sg.clip_border_shape != v.paint.visual.border_shape_bytes) {
    sg.clip_border_shape.assign(v.paint.visual.border_shape_bytes.begin(), v.paint.visual.border_shape_bytes.end());
  }
  sg.clip_border_width = bw;
  auto* clip = static_cast<QSGClipNode*>(sg.clip_parent);
  const QRectF r(QPointF(), v.local.size());
  const bool rectangular = v.clips && !has_clip_path && !has_border_shape && radius <= 0.0;
  clip->setClipRect(r);  // the rectangular / software path
  clip->setIsRectangular(rectangular);
  QSGGeometry* g = nullptr;
  if (rectangular) {
    g = new QSGGeometry(QSGGeometry::defaultAttributes_Point2D(), 4);
    QSGGeometry::updateRectGeometry(g, r);
    g->setDrawingMode(QSGGeometry::DrawTriangleStrip);
  } else {
    QPainterPath p = has_border_shape ? box_shape_path(r, v.paint.visual.border_shape_bytes, static_cast<float>(bw))
                     : v.clips        ? rounded_path(r, radius, curve)
                                      : box_shape_path(r, v.paint.visual.clip_path_bytes);
    if (v.clips && has_clip_path) p = p.intersected(box_shape_path(r, v.paint.visual.clip_path_bytes));
    g = path_clip_geometry(p);
  }
  clip->setGeometry(g);  // deletes the previous one (owned)
  clip->setFlag(QSGNode::OwnsGeometry, true);
  clip->markDirty(QSGNode::DirtyGeometry);
}

/// Uploads `v`'s GUI-rasterized images when they changed since this wrapper last showed them.
/// Returns `false` while the raster is not `v`'s current paint (never rasterized, or polished
/// before its last change): the record must stay queued until `updatePolish` catches up.
bool update_visual(NodeSG& sg, const QuickNodeView& v, QQuickWindow& window, SceneGraphStats& stats) {
  const QuickRaster& r = v.raster;
  if (r.generation == 0u) return false;  // nothing rasterized yet (a fresh wrapper's 0 is no match)
  const bool current = r.generation == v.paint_generation;
  if (sg.painted_generation == r.generation && sg.painted_dpr == r.dpr) {
    ++stats.texturesReused;
    return current;
  }
  sg.painted_generation = r.generation;
  sg.painted_dpr = r.dpr;
  QSGNode* const after_shadow = sg.rect != nullptr ? static_cast<QSGNode*>(sg.rect)
                                : sg.painted.node != nullptr ? static_cast<QSGNode*>(sg.painted.node)
                                                             : sg.clip_parent;
  sg.set_quad(sg.shadow, window, r.shadow, r.shadow_rect, after_shadow);
  const QRectF box(QPointF(), v.local.size());
  sg.set_quad(sg.painted, window, r.painted, box, sg.clip_parent);
  if (!r.solid) {
    sg.drop_rect();
  } else {
    if (sg.rect == nullptr) ++stats.solidRectNodes;
    sg.set_rect(box, v.paint.visual.background);
  }
  sg.set_quad(sg.fade_overlay, window, r.fade_overlay, box, nullptr, sg.clip_parent);  // inside clip, above scroll
  sg.set_quad(sg.foreground, window, r.foreground, box, nullptr);  // above `clip_parent` (children)
  return current;
}

NodeSG& ensure(RootSG& root, QuickNodeView& v, SceneGraphStats& stats) {
  if (v.sg != nullptr) {
    ++stats.nodesReused;
    return *v.sg;
  }
  auto sg = std::make_unique<NodeSG>(v.id);
  v.sg = sg.get();
  root.index[v.id] = std::move(sg);
  return *v.sg;
}

QMatrix4x4 to_qmat4(const host::Mat4& m) {
  return QMatrix4x4(
      m.m[0], m.m[4], m.m[8],  m.m[12],
      m.m[1], m.m[5], m.m[9],  m.m[13],
      m.m[2], m.m[6], m.m[10], m.m[14],
      m.m[3], m.m[7], m.m[11], m.m[15]);
}

bool is_backface_culled(const QuickNodeView& v) noexcept {
  if (!v.transform.is_backface_hidden()) return false;
  const QuickNodeView* chain[16];
  int n = 0;
  for (const QuickNodeView* cur = &v; cur != nullptr && n < 16; cur = cur->parent) {
    chain[n++] = cur;
    if (cur->top_layer) break;
  }
  host::Mat4 mat = host::Mat4::identity();
  for (int i = n - 1; i >= 0; --i) {
    const QuickNodeView* cur = chain[i];
    const float w = static_cast<float>(cur->local.width()), h = static_cast<float>(cur->local.height());
    const float px = static_cast<float>(cur->top_layer ? cur->top_layer_pos.x() : cur->local.x());
    const float py = static_cast<float>(cur->top_layer ? cur->top_layer_pos.y() : cur->local.y());
    mat = mat * host::Mat4::translation(px, py);
    if (cur->transform.has_transform_ops()) mat = mat * cur->transform.matrix_3d(w, h);
    if (i > 0) {
      if (!cur->transform.is_preserve_3d()) mat = mat.flatten_z();
      host::Mat4 p{};
      if (cur->transform.child_perspective_matrix(0.0f, 0.0f, w, h, p)) mat = mat * p;
      mat = mat * host::Mat4::translation(static_cast<float>(-cur->scroll.x()), static_cast<float>(-cur->scroll.y()));
    }
  }
  return mat.is_backface(static_cast<float>(v.local.width()) * 0.5f, static_cast<float>(v.local.height()) * 0.5f);
}

/// `v`'s node matrix: its box at `pos` in the parent, then its 2D/3D `nv.transform`.
QMatrix4x4 placement(const QuickNodeView& v, QPointF pos) {
  QMatrix4x4 m;
  m.translate(static_cast<float>(pos.x()), static_cast<float>(pos.y()));
  if (!v.transform.has_transform_ops()) return m;
  const float w = static_cast<float>(v.local.width()), h = static_cast<float>(v.local.height());
  return m * to_qmat4(v.transform.matrix_3d(w, h));
}

/// Returns `false` while `v`'s raster is stale (see `update_visual`).
bool update_node(RootSG& root, QuickNodeView& v, QQuickWindow& window, SceneGraphStats& stats) {
  NodeSG& sg = ensure(root, v, stats);
  const QPointF pos = v.top_layer ? v.top_layer_pos : v.local.topLeft();
  const QMatrix4x4 m = placement(v, pos);
  if (sg.matrix() != m) sg.setMatrix(m);
  const qreal opacity = (v.visible && !is_backface_culled(v)) ? v.opacity : 0.0;
  if (sg.opacity->opacity() != opacity) sg.opacity->setOpacity(opacity);
  update_clip(sg, v);
  QMatrix4x4 s;
  host::Mat4 persp{};
  if (v.transform.child_perspective_matrix(0.0f, 0.0f, static_cast<float>(v.local.width()),
                                           static_cast<float>(v.local.height()), persp)) {
    s = to_qmat4(persp);
  }
  s.translate(static_cast<float>(-v.scroll.x()), static_cast<float>(-v.scroll.y()));
  if (sg.scroll->matrix() != s) sg.scroll->setMatrix(s);
  return update_visual(sg, v, window, stats);
}

void relink(RootSG& root, QSGNode* container, QuickNodeView& parent, QQuickWindow& window, SceneGraphStats& stats,
            std::vector<QuickNodeView*>& stale) {
  // Wrappers are not owned by their parent: removing them only detaches.
  while (QSGNode* c = container->firstChild()) container->removeChildNode(c);
  if (parent.raster.captures_subtree) {
    parent.children_dirty = false;
    return;
  }
  std::vector<QuickNodeView*> kids = parent.children;
  std::sort(kids.begin(), kids.end(), paints_before);
  for (QuickNodeView* k : kids) {
    if (k->sg == nullptr && !update_node(root, *k, window, stats)) stale.push_back(k);
    if (QSGNode* old = k->sg->parent(); old != nullptr) old->removeChildNode(k->sg);
    container->appendChildNode(k->sg);
  }
  parent.children_dirty = false;
}

}  // namespace

QSGNode* sync_scene_graph(QSGNode* old_root, NvQtQuickItem::Impl& impl, QQuickWindow& window) {
  auto* root = static_cast<RootSG*>(old_root);
  if (root == nullptr) {
    // First pass, or Qt dropped the previous tree (window change): nothing old exists anymore.
    root = new RootSG();
    impl.reset_scene_graph();
  }
  SceneGraphStats& stats = impl.stats_;
  const QSizeF item_size(impl.config().width, impl.config().height);
  const bool need_top_layer =
      impl.top_layers_dirty_ || (!impl.top_layers_.empty() && root->last_item_size != item_size);
  if (impl.sg_dirty_.empty() && impl.sg_dead_.empty() && !need_top_layer) return root;
  ++stats.syncCount;

  // 1. Wrappers of destroyed records (deleting one detaches it and its children, which may be
  //    live wrappers awaiting their new parent).
  for (NodeSG* dead : impl.sg_dead_) {
    if (auto it = root->index.find(dead->id); it != root->index.end() && it->second.get() == dead) {
      root->index.erase(it);
    }
  }
  impl.sg_dead_.clear();

  // 2. Dirty records' properties and visuals; 3. child lists whose membership / order changed.
  std::vector<QuickNodeView*> dirty;
  dirty.swap(impl.sg_dirty_);
  std::erase(dirty, nullptr);  // destroyed since queued
  for (QuickNodeView* v : dirty) v->sg_dirty_slot = -1;
  std::vector<QuickNodeView*> stale;  // shown before `updatePolish` rasterized their paint
  for (QuickNodeView* v : dirty) {
    if (v == &impl.root_) continue;
    if (!update_node(*root, *v, window, stats)) stale.push_back(v);
    ++stats.nodesUpdated;
  }
  const QSizeF item(impl.config().width, impl.config().height);
  root->background->setRect(QRectF(QPointF(), item));
  root->background->setColor(impl.root_.paint.visual.background);
  if (impl.root_.raster.captures_subtree && !impl.root_.raster.painted.isNull()) {
    if (root->root_painted_generation != impl.root_.raster.generation || root->root_painted_dpr != impl.root_.raster.dpr) {
      root->root_painted_generation = impl.root_.raster.generation;
      root->root_painted_dpr = impl.root_.raster.dpr;
      std::unique_ptr<QSGTexture> tex(window.createTextureFromImage(impl.root_.raster.painted));
      if (root->composite.node == nullptr) {
        root->composite.node = new QSGSimpleTextureNode();
        root->composite.node->setFiltering(QSGTexture::Linear);
        root->insertChildNodeBefore(root->composite.node, root->container);
      }
      root->composite.node->setTexture(tex.get());
      root->composite.node->setRect(QRectF(QPointF(), item));
      root->composite.texture = std::move(tex);
    }
  } else if (root->composite.node != nullptr) {
    root->removeChildNode(root->composite.node);
    delete root->composite.node;
    root->composite.node = nullptr;
    root->composite.texture.reset();
    root->root_painted_generation = 0u;
  }
  for (QuickNodeView* v : dirty) {
    if (!v->children_dirty) continue;
    QSGNode* container = v == &impl.root_ ? root->container : v->sg->scroll;
    relink(*root, container, *v, window, stats, stale);
  }
  if (need_top_layer) {
    while (QSGNode* c = root->top_layer_container->firstChild()) root->top_layer_container->removeChildNode(c);
    size_t scrim_idx = 0u;
    for (const auto& ov : impl.top_layers_) {
      if (const host::ScrimColor c = host::ScrimColor::of(ov.item); c.painted()) {  // the item's backdrop color
        if (scrim_idx == root->scrim_nodes.size()) {
          auto s = std::make_unique<QSGSimpleRectNode>();
          s->setFlag(QSGNode::OwnedByParent, false);
          root->scrim_nodes.push_back(std::move(s));
        }
        QSGSimpleRectNode* scrim = root->scrim_nodes[scrim_idx++].get();
        scrim->setRect(QRectF(QPointF(), item));
        scrim->setColor(QColor(c.r, c.g, c.b, c.a));
        root->top_layer_container->appendChildNode(scrim);
      }
      if (ov.view->sg == nullptr && !update_node(*root, *ov.view, window, stats)) stale.push_back(ov.view);
      if (ov.view->sg != nullptr) {
        const QMatrix4x4 m = placement(*ov.view, QPointF(ov.item.x, ov.item.y));
        if (ov.view->sg->matrix() != m) ov.view->sg->setMatrix(m);
        if (QSGNode* old = ov.view->sg->parent(); old != nullptr) old->removeChildNode(ov.view->sg);
        root->top_layer_container->appendChildNode(ov.view->sg);
      }
    }
    root->last_item_size = item;
    impl.top_layers_dirty_ = false;
  }
  stats.retainedNodes = static_cast<uint32_t>(root->index.size());
  if (!stale.empty()) impl.defer_upload(stale);
  return root;
}

const QSGNode* find_node_sg(const QSGNode* root, uint32_t node_id) noexcept {
  if (root == nullptr) return nullptr;
  const auto& index = static_cast<const RootSG*>(root)->index;
  const auto it = index.find(node_id);
  return it != index.end() ? it->second.get() : nullptr;
}

}  // namespace nv::qt
