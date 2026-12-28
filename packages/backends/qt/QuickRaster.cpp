// GUI-thread rasterization of the Qt Quick records (`NvQtQuickItem::updatePolish`).
#include <nv/qt/quick_internal.hpp>

#include <QLinearGradient>
#include <QMatrix4x4>
#include <QPainter>
#include <QPainterPath>
#include <QQuickTransform>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nv::qt {

namespace {

template <class Paint>
QImage raster(QSizeF size, qreal dpr, Paint&& paint) {
  const QSize px(std::max(1, static_cast<int>(std::ceil(size.width() * dpr))),
                 std::max(1, static_cast<int>(std::ceil(size.height() * dpr))));
  QImage image(px, QImage::Format_ARGB32_Premultiplied);
  if (image.isNull()) return image;
  image.setDevicePixelRatio(dpr);
  image.fill(Qt::transparent);
  QPainter p(&image);
  p.setRenderHint(QPainter::Antialiasing, true);
  paint(p);
  return image;
}

QTransform child_local_transform(const QuickNodeView& c) noexcept {
  const QRectF& loc = c.effective_local();
  QTransform xf;
  xf.translate(loc.x(), loc.y());
  if (c.transform.has_transform_ops()) {
    const host::Affine2D a = c.transform.matrix(static_cast<float>(loc.width()), static_cast<float>(loc.height()));
    xf = QTransform(a.a, a.b, a.c, a.d, a.tx, a.ty) * xf;
  }
  return xf;
}

QRectF quick_subtree_bounds(const QuickNodeView& v) {
  const QRectF box(QPointF(), v.local.size());
  const qreal filter_out = !v.paint.visual.filter.empty()
                               ? std::ceil(static_cast<qreal>(host::filter_paint_outset(v.paint.visual.filter)))
                               : 0.0;
  QRectF bounds = filter_out > 0.0 ? box.adjusted(-filter_out, -filter_out, filter_out, filter_out) : box;
  if (v.parent == nullptr || v.clips) return bounds;
  const auto cm = host::decode_cutout_mask(v.paint.visual.mask_image_bytes);
  if (!v.paint.visual.filter.empty() || (cm.has_value() && !host::cutout_clip_to_box(*cm))) {
    auto visit = [&](auto&& self, const QuickNodeView& cur, const QTransform& parent_tf) -> void {
      QTransform base = parent_tf;
      base.translate(-cur.scroll.x(), -cur.scroll.y());
      for (const QuickNodeView* c : cur.paint_order) {
        if (c == nullptr || c->top_layer || c->display_none || c->opacity <= 0.0) continue;
        const QTransform ctf = child_local_transform(*c) * base;
        if (c->visible) {
          QRectF cbox = QRectF(QPointF(), c->local.size()).marginsAdded(outer_decoration_margins(c->paint.visual));
          if (!c->paint.visual.filter.empty()) {
            const qreal fo = std::ceil(static_cast<qreal>(host::filter_paint_outset(c->paint.visual.filter)));
            cbox = cbox.adjusted(-fo, -fo, fo, fo);
          }
          bounds = bounds.united(ctf.mapRect(cbox));
        }
        if (!c->clips) self(self, *c, ctf);
      }
    };
    visit(visit, v, QTransform());
  }
  const QRectF clamped = bounds.intersected(box.adjusted(-2048.0, -2048.0, 2048.0, 2048.0));
  const qreal l = std::floor(clamped.left()), t = std::floor(clamped.top());
  return QRectF(l, t, std::max(1.0, std::ceil(clamped.right()) - l), std::max(1.0, std::ceil(clamped.bottom()) - t));
}

void paint_quick_subtree_into(QImage& canvas, QPainter& p, const QuickNodeView& v, qreal dpr,
                              const QtPaintRegistry* components) {
  if (v.display_none) return;
  const QSizeF size = v.local.size();
  if (!(size.width() > 0.0) || !(size.height() > 0.0)) return;
  const QRectF box(QPointF(), size);
  const bool has_cutout = is_cutout_mask(v.paint.visual.mask_image_bytes);
  if (has_cutout) { p.save(); apply_qt_cutout_clip(p, box, v.paint.visual.mask_image_bytes); }
  if (v.visible) {
    if (v.parent == nullptr) { if (v.paint.visual.background.alpha() > 0) p.fillRect(box, v.paint.visual.background); }
    else paint_node(p, box, v.paint, components);
  }
  if (!v.paint_order.empty()) {
    std::vector<const QuickNodeView*> kids;
    kids.reserve(v.paint_order.size());
    for (const QuickNodeView* c : v.paint_order) if (c != nullptr && !c->top_layer && !c->display_none && c->opacity > 0.0) kids.push_back(c);
    p.save();
    if (v.paint.visual.has_clip_path()) p.setClipPath(box_shape_path(box, v.paint.visual.clip_path_bytes), Qt::IntersectClip);
    if (v.clips) {
      if (v.paint.visual.has_border_shape()) p.setClipPath(box_shape_path(box, v.paint.visual.border_shape_bytes, static_cast<float>(v.paint.visual.border_width)), Qt::IntersectClip);
      else if (v.paint.visual.radius > 0.0) p.setClipPath(rounded_path(box, v.paint.visual.radius, v.paint.visual.corner_curve), Qt::IntersectClip);
      else p.setClipRect(box, Qt::IntersectClip);
    }
    p.translate(-v.scroll);
    for (const QuickNodeView* c : kids) {
      const QSizeF csz = c->local.size();
      if (!(csz.width() > 0.0) || !(csz.height() > 0.0)) continue;
      if (c->visible && !c->paint.visual.backdrop_filter.empty()) {
        const QTransform child_tf = child_local_transform(*c) * p.worldTransform();
        const QRectF cbox(QPointF(), csz);
        const qreal pad = std::ceil(static_cast<qreal>(host::filter_paint_outset(c->paint.visual.backdrop_filter)));
        const QRect dev = QTransform::fromScale(dpr, dpr)
                              .mapRect(child_tf.mapRect(cbox).adjusted(-pad, -pad, pad, pad))
                              .toAlignedRect()
                              .intersected(canvas.rect());
        if (!dev.isEmpty()) {
          QImage bg_patch = canvas.copy(dev);
          if (!bg_patch.isNull()) {
            bg_patch.setDevicePixelRatio(dpr);
            apply_filter_stages(bg_patch, c->paint.visual.backdrop_filter, static_cast<float>(dpr), true);
            p.save();
            p.setTransform(child_local_transform(*c), true);
            if (c->paint.visual.has_border_shape()) {
              p.setClipPath(box_shape_path(cbox, c->paint.visual.border_shape_bytes, 0.0f), Qt::IntersectClip);
            } else if (c->paint.visual.radius > 0.0) {
              p.setClipPath(rounded_path(cbox, c->paint.visual.radius, c->paint.visual.corner_curve), Qt::IntersectClip);
            } else {
              p.setClipRect(cbox, Qt::IntersectClip);
            }
            p.resetTransform();
            p.setOpacity(p.opacity() * c->opacity);
            p.drawImage(QPointF(static_cast<qreal>(dev.x()) / dpr, static_cast<qreal>(dev.y()) / dpr), bg_patch);
            p.restore();
          }
        }
      }
      const uint8_t bm = c->paint.visual.mix_blend_mode;
      const bool c_non_cutout_mask = c->paint.visual.has_mask_image() && !is_cutout_mask(c->paint.visual.mask_image_bytes);
      const bool needs_iso = bm != NV_BLEND_MODE_NORMAL || c_non_cutout_mask || !c->paint.visual.filter.empty() ||
                             quick_has_blended_child(*c) || quick_has_backdrop_filter_child(*c) || c->opacity < 0.999;
      if (needs_iso) {
        QRectF sub_rect;
        const QImage sub = rasterize_quick_subtree_image(*c, dpr, components, &sub_rect);
        if (sub.isNull()) continue;
        if (is_qt_hsl_blend_mode(bm)) {
          const QTransform child_tf = child_local_transform(*c) * p.worldTransform();
          const QRect dev = QTransform::fromScale(dpr, dpr).mapRect(child_tf.mapRect(sub_rect)).toAlignedRect().intersected(canvas.rect());
          if (!dev.isEmpty()) {
            QImage src_patch(dev.size(), QImage::Format_ARGB32_Premultiplied), bg_patch = canvas.copy(dev);
            if (!src_patch.isNull() && !bg_patch.isNull()) {
              src_patch.setDevicePixelRatio(dpr); src_patch.fill(Qt::transparent);
              {
                QPainter sp(&src_patch);
                sp.setRenderHint(QPainter::Antialiasing, true);
                sp.translate(-static_cast<qreal>(dev.x()) / dpr, -static_cast<qreal>(dev.y()) / dpr);
                sp.setTransform(child_tf, true);
                sp.drawImage(sub_rect.topLeft(), sub);
              }
              blend_hsl_onto_qimage(bg_patch, src_patch, QPoint(0, 0), bm, p.opacity() * c->opacity);
              bg_patch.setDevicePixelRatio(dpr);
              p.save(); p.resetTransform(); p.setOpacity(1.0); p.setCompositionMode(QPainter::CompositionMode_Source);
              p.drawImage(QPointF(static_cast<qreal>(dev.x()) / dpr, static_cast<qreal>(dev.y()) / dpr), bg_patch);
              p.restore();
            }
          }
        } else {
          p.save();
          p.setTransform(child_local_transform(*c), true);
          p.setOpacity(p.opacity() * c->opacity);
          if (bm != NV_BLEND_MODE_NORMAL) p.setCompositionMode(qt_composition_mode(bm));
          p.drawImage(sub_rect.topLeft(), sub);
          p.restore();
        }
      } else {
        p.save();
        p.setTransform(child_local_transform(*c), true);
        paint_quick_subtree_into(canvas, p, *c, dpr, components);
        p.restore();
      }
    }
    p.restore();
  }
  if (v.visible && v.parent != nullptr && components != nullptr && (v.paint.active_paint & components->paint_foreground_mask()).any()) {
    paint_node_foreground(p, box, v.paint, components);
  }
  if (has_cutout) p.restore();
  if (v.paint.visual.has_mask_image() && !has_cutout) apply_qt_mask_image(p, box, v.paint.visual.mask_image_bytes);
}

}  // namespace

QImage rasterize_quick_subtree_image(const QuickNodeView& v, qreal dpr, const QtPaintRegistry* components, QRectF* out_rect) {
  const QSizeF size = v.local.size();
  if (!(size.width() > 0.0) || !(size.height() > 0.0)) return QImage();
  const QRectF bounds = quick_subtree_bounds(v);
  if (out_rect != nullptr) *out_rect = bounds;
  const qreal base_dpr = dpr > 0.0 ? dpr : 1.0;
  const qreal render_dpr = std::min(base_dpr, std::min(4096.0 / std::max(1.0, bounds.width()),
                                                       4096.0 / std::max(1.0, bounds.height())));
  const QSize px(std::clamp(static_cast<int>(std::ceil(bounds.width() * render_dpr)), 1, 4096),
                 std::clamp(static_cast<int>(std::ceil(bounds.height() * render_dpr)), 1, 4096));
  QImage image(px, QImage::Format_ARGB32_Premultiplied);
  if (image.isNull()) return image;
  image.setDevicePixelRatio(render_dpr);
  image.fill(Qt::transparent);
  QPainter p(&image);
  p.setRenderHint(QPainter::Antialiasing, true);
  p.translate(-bounds.topLeft());
  paint_quick_subtree_into(image, p, v, render_dpr, components);
  if (p.isActive()) p.end();
  if (!v.paint.visual.filter.empty()) {
    apply_filter_stages(image, v.paint.visual.filter, static_cast<float>(render_dpr), false);
  }
  return image;
}

void NvQtQuickItem::Impl::rasterize_dirty(qreal dpr) {
  for (QuickNodeView* v : sg_dirty_) {
    if (v != nullptr && (v != &root_ || quick_captures_subtree(root_) || root_.raster.captures_subtree)) rasterize(*v, dpr);
  }
}

void NvQtQuickItem::Impl::rasterize(QuickNodeView& v, qreal dpr) {
  QuickRaster& r = v.raster;
  if (r.generation == v.paint_generation && r.dpr == dpr) return;
  r.generation = v.paint_generation; r.dpr = dpr;
  if (&v == &root_) v.local = QRectF(0.0, 0.0, config().width, config().height);
  const QSizeF size = v.local.size();
  const bool empty = size.width() <= 0.0 || size.height() <= 0.0;
  const BoxVisual& visual = v.paint.visual;
  const bool prev_capture = r.captures_subtree;
  r.captures_subtree = !v.display_none && !empty && quick_captures_subtree(v);
  if (r.captures_subtree != prev_capture) v.children_dirty = true;
  r.shadow = QImage(); r.shadow_rect = QRectF(); r.painted_rect = QRectF();
  r.fade_overlay = QImage();
  if (v.display_none) {
    r.painted = QImage(); r.foreground = QImage(); r.solid = false;
    return;
  }
  if (!empty && v.visible && visual.has_outer_decoration()) {
    const QMarginsF m = outer_decoration_margins(visual);
    const QRectF area = QRectF(QPointF(), size).marginsAdded(m);
    if (ShadowCanvas c = shadow_canvas(area.size(), dpr); !c.image.isNull()) {
      QPainter p(&c.image); p.setRenderHint(QPainter::Antialiasing, true); p.scale(c.scale, c.scale);
      const QRectF local(QPointF(m.left(), m.top()), size);
      const bool cut = is_cutout_mask(visual.mask_image_bytes);
      if (cut) { p.save(); apply_qt_cutout_clip(p, local, visual.mask_image_bytes); }
      paint_box_outer_shadows(p, local, visual);
      paint_outer_box_outline(p, QRectF(QPointF(), area.size()), local, visual);
      if (cut) p.restore();
      r.shadow_rect = c.logical_rect(area.topLeft()); r.shadow = std::move(c.image);
    }
  }
  if (!empty && v.visible && v.scrollable && v.fading_edge_length > 0.0f) {
    qreal cw = size.width(), ch = size.height();
    for (const QuickNodeView* c : v.children) { cw = std::max(cw, c->local.right()); ch = std::max(ch, c->local.bottom()); }
    const auto stops = host::resolve_scroll_fading_stops(
        static_cast<float>(v.scroll.x()), static_cast<float>(v.scroll.y()), static_cast<float>(cw), static_cast<float>(ch),
        static_cast<float>(size.width()), static_cast<float>(size.height()), v.fading_edge_length,
        v.scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v.scroll_axes == NV_SCROLL_AXES_BOTH,
        v.scroll_axes == NV_SCROLL_AXES_VERTICAL || v.scroll_axes == NV_SCROLL_AXES_BOTH);
    if (stops.x || stops.y) {
      QColor bg = root_.paint.visual.background;
      for (const QuickNodeView* a = &v; a != nullptr; a = a->parent) if (a->paint.visual.background.alpha() > 0) { bg = a->paint.visual.background; break; }
      if (bg.alpha() == 0) bg = Qt::white;
      const QRectF vp(QPointF(), size);
      r.fade_overlay = raster(size, dpr, [&](QPainter& p) {
        auto paint_axis = [&](const host::FadingEdgeStops& st, bool horiz) {
          QLinearGradient grad(vp.topLeft(), horiz ? vp.topRight() : vp.bottomLeft());
          for (int k = 0; k < 4; ++k) { QColor c = bg; c.setAlphaF(std::clamp(1.0 - static_cast<double>(st.alphas[k]), 0.0, 1.0) * bg.alphaF()); grad.setColorAt(st.positions[k], c); }
          p.fillRect(vp, grad);
        };
        if (stops.y) paint_axis(*stops.y, false);
        if (stops.x) paint_axis(*stops.x, true);
      });
    }
  }
  if (r.captures_subtree) {
    r.solid = false; r.foreground = QImage();
    r.painted = rasterize_quick_subtree_image(v, dpr, &paint_components(), &r.painted_rect);
    return;
  }
  if (!v.visible || empty || &v == &root_ || v.paint.paints_only_background()) {
    r.painted = QImage(); r.foreground = QImage();
    r.solid = v.visible && !empty && &v != &root_ && visual.background.alpha() > 0;
    return;
  }
  r.solid = false;
  r.painted = raster(size, dpr, [&](QPainter& p) { paint_node(p, QRectF(QPointF(), size), v.paint, &paint_components()); });
  r.foreground = (v.paint.active_paint & paint_components().paint_foreground_mask()).any()
      ? raster(size, dpr, [&](QPainter& p) { paint_node_foreground(p, QRectF(QPointF(), size), v.paint, &paint_components()); })
      : QImage();
  if (v.paint.active_paint.any()) ++stats_.componentRasterizations;
  else if (v.paint.content == NodeContent::Text) ++stats_.textRasterizations;
  else ++stats_.boxRasterizations;
}

uint16_t NvQtQuickItem::Impl::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables, uint32_t index) const noexcept {
  if (const NvNodeRow* row = scene.row(index))
    if (auto* n = host->native_components_.native_for_slot(row->primary_slot)) return n->subtag(scene, tables, index);
  return 0u;
}

namespace {

class NvQtMatrixTransform final : public QQuickTransform {
 public:
  explicit NvQtMatrixTransform(QObject* parent) : QQuickTransform(parent) {}
  void set_matrix(const QMatrix4x4& m) {
    if (mat_ == m) return;
    mat_ = m;
    update();
  }
  void applyTo(QMatrix4x4* matrix) const override { *matrix *= mat_; }

 private:
  QMatrix4x4 mat_;
};

bool mat4_is_pure_translation(const host::Mat4& m) noexcept {
  constexpr float kEps = 1e-6f;
  return m.is_2d_affine() && std::fabs(m.m[0] - 1.0f) <= kEps && std::fabs(m.m[1]) <= kEps &&
         std::fabs(m.m[4]) <= kEps && std::fabs(m.m[5] - 1.0f) <= kEps;
}

bool mat4_is_singular_2d(const host::Mat4& m) noexcept {
  const double h00 = m.m[0], h01 = m.m[4], h02 = m.m[12];
  const double h10 = m.m[1], h11 = m.m[5], h12 = m.m[13];
  const double h20 = m.m[3], h21 = m.m[7], h22 = m.m[15];
  const double det = h00 * (h11 * h22 - h12 * h21) - h01 * (h10 * h22 - h12 * h20) +
                     h02 * (h10 * h21 - h11 * h20);
  return !std::isfinite(det) || std::fabs(det) < 1e-10;
}

}  // namespace

void NvQtQuickItem::Impl::sync_native_item_transform(QuickNodeView& v) {
  if (v.native_item == nullptr) return;
  bool eff_visible = v.visible;
  qreal eff_opacity = 1.0;
  for (const QuickNodeView* cur = &v; cur != nullptr && cur != &root_; cur = cur->parent) {
    if (cur->display_none) eff_visible = false;
    eff_opacity *= cur->opacity;
    if (cur->top_layer) break;
  }
  std::vector<const QuickNodeView*> chain;
  chain.reserve(16u);
  for (const QuickNodeView* cur = &v; cur != nullptr && cur != &root_;
       cur = (cur->paint_host != nullptr ? cur->paint_host : cur->parent)) {
    chain.push_back(cur);
    if (cur->top_layer) break;
  }
  host::Mat4 mat = host::Mat4::identity();
  for (size_t i = chain.size(); i-- > 0u;) {
    const QuickNodeView* cur = chain[i];
    const QRectF& loc = cur->effective_local();
    const QPointF pos = cur->top_layer ? cur->top_layer_pos : loc.topLeft();
    const float w = static_cast<float>(loc.width()), h = static_cast<float>(loc.height());
    mat = mat * host::Mat4::translation(static_cast<float>(pos.x()), static_cast<float>(pos.y()));
    if (cur->transform.has_transform_ops()) mat = mat * cur->transform.matrix_3d(w, h);
    if (cur->transform.is_backface_hidden() && mat.is_backface(w * 0.5f, h * 0.5f)) eff_visible = false;
    if (i > 0) {
      if (!cur->transform.is_preserve_3d()) mat = mat.flatten_z();
      host::Mat4 persp{};
      if (cur->transform.child_perspective_matrix(0.0f, 0.0f, w, h, persp)) mat = mat * persp;
      mat = mat * host::Mat4::translation(static_cast<float>(-cur->scroll.x()), static_cast<float>(-cur->scroll.y()));
    }
  }
  if (mat4_is_singular_2d(mat)) eff_visible = false;
  v.native_item->setSize(v.local.size());
  v.native_item->setVisible(eff_visible);
  v.native_item->setOpacity(eff_opacity);
  NvQtMatrixTransform* xf = nullptr;
  for (QObject* child : v.native_item->children()) {
    if (auto* existing = dynamic_cast<NvQtMatrixTransform*>(child)) { xf = existing; break; }
  }
  if (mat4_is_pure_translation(mat)) {
    v.native_item->setPosition(QPointF(static_cast<qreal>(mat.m[12]), static_cast<qreal>(mat.m[13])));
    if (xf != nullptr) xf->set_matrix(QMatrix4x4());
  } else {
    v.native_item->setPosition(QPointF(0.0, 0.0));
    if (xf == nullptr) {
      xf = new NvQtMatrixTransform(v.native_item);
      xf->prependToItem(v.native_item);
    }
    xf->set_matrix(mat4_to_qmat4(mat));
  }
}

void NvQtQuickItem::Impl::sync_subtree_native_items(QuickNodeView& v) {
  if (native_item_count_ == 0u) return;
  if (v.native_item != nullptr) sync_native_item_transform(v);
  for (QuickNodeView* c : v.children) {
    if (c != nullptr && !c->top_layer) sync_subtree_native_items(*c);
  }
}

QuickNodeView* NvQtQuickItem::Impl::Adapter::adopt_mounted(uint32_t id, uint8_t primary_slot, QQuickItem* item, QtQuickNativeViewComponent*) {
  auto* v = new QuickNodeView();
  v->id = id; v->primary_slot = primary_slot; v->native_item = item;
  if (item != nullptr) {
    ++host->native_item_count_;
    if (item->parentItem() == nullptr) item->setParentItem(host->owner_);
  }
  return v;
}

QQuickItem* NvQtQuickItem::Impl::Adapter::detach_unmounted(uint32_t id, Handle& view) {
  QQuickItem* item = std::exchange(view->native_item, nullptr);
  if (item != nullptr) {
    if (host->native_item_count_ > 0u) --host->native_item_count_;
    item->setParentItem(nullptr);
  }
  destroy(id, view);
  return item;
}

void NvQtQuickItem::Impl::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables, QuickNodeView*& v, uint32_t index) {
  if (v == nullptr) return;
  host->update_record(*v, host::read_node(scene, tables, index, host::resolve_inherited_text_style(scene, tables.typography, index)));
  if (v->native_item != nullptr) host->sync_native_item_transform(*v);
}

}  // namespace nv::qt
