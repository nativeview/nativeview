// GUI-thread rasterization of the Qt Quick records (`NvQtQuickItem::updatePolish`). Text
// shaping (`QTextLayout`, `QFontMetricsF`), font resolution, image decoding, and shadow blurs run
// here, never in `updatePaintNode`: with the threaded render loop that runs on the render thread,
// where Qt's font machinery is not safe to use. The render thread only uploads the images
// (SGBuilder.cpp).
#include <nv/qt/quick_internal.hpp>

#include <QFontMetricsF>
#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>

#include <algorithm>
#include <cmath>
#include <vector>

namespace nv::qt {

namespace {

/// A premultiplied HiDPI canvas of logical `size`, cleared, with a painter set up by `paint`.
template <class Paint>
QImage raster(QSizeF size, qreal dpr, Paint&& paint) {
  const QSize px(std::max(1, static_cast<int>(std::ceil(size.width() * dpr))),
                 std::max(1, static_cast<int>(std::ceil(size.height() * dpr))));
  QImage image(px, QImage::Format_ARGB32_Premultiplied);
  if (image.isNull()) return image;  // unallocatable: nothing painted (never a null-device painter)
  image.setDevicePixelRatio(dpr);
  image.fill(Qt::transparent);
  QPainter p(&image);
  p.setRenderHint(QPainter::Antialiasing, true);
  paint(p);
  return image;
}

void paint_quick_subtree_into(QImage& canvas, QPainter& p, const QuickNodeView& v, qreal dpr,
                              const QtPaintRegistry* components) {
  const QSizeF size = v.local.size();
  if (!(size.width() > 0.0) || !(size.height() > 0.0)) return;
  const QRectF box(QPointF(), size);
  if (v.parent == nullptr) {
    if (v.paint.visual.background.alpha() > 0) p.fillRect(box, v.paint.visual.background);
  } else {
    paint_node(p, box, v.paint, components);
  }
  if (!v.children.empty()) {
    std::vector<const QuickNodeView*> kids;
    kids.reserve(v.children.size());
    for (const QuickNodeView* c : v.children) {
      if (c != nullptr && !c->top_layer && c->visible && c->opacity > 0.0) kids.push_back(c);
    }
    std::sort(kids.begin(), kids.end(), paints_before);
    p.save();
    if (v.clips) {
      if (v.paint.visual.has_border_shape()) {
        p.setClipPath(box_shape_path(box, v.paint.visual.border_shape_bytes, static_cast<float>(v.paint.visual.border_width)));
      } else if (v.paint.visual.radius > 0.0) {
        p.setClipPath(rounded_path(box, v.paint.visual.radius, v.paint.visual.corner_curve));
      } else {
        p.setClipRect(box);
      }
    }
    p.translate(-v.scroll);
    for (const QuickNodeView* c : kids) {
      const QSizeF csz = c->local.size();
      if (!(csz.width() > 0.0) || !(csz.height() > 0.0)) continue;
      const uint8_t bm = c->paint.visual.mix_blend_mode;
      const bool needs_iso = bm != NV_BLEND_MODE_NORMAL || c->paint.visual.has_mask_image() ||
                             quick_has_blended_child(*c) || c->opacity < 0.999;
      if (needs_iso) {
        const QImage sub = rasterize_quick_subtree_image(*c, dpr, components);
        if (sub.isNull()) continue;
        const bool has_tf = c->transform.has_transform_ops();
        if (is_qt_hsl_blend_mode(bm)) {
          QTransform child_tf = p.worldTransform();
          child_tf.translate(c->local.x(), c->local.y());
          if (has_tf) {
            const host::Affine2D a = c->transform.matrix(static_cast<float>(csz.width()), static_cast<float>(csz.height()));
            child_tf = QTransform(a.a, a.b, a.c, a.d, a.tx, a.ty) * child_tf;
          }
          const QRect dev_rect =
              QTransform::fromScale(dpr, dpr).mapRect(child_tf.mapRect(QRectF(QPointF(), csz))).toAlignedRect().intersected(canvas.rect());
          if (!dev_rect.isEmpty()) {
            QImage src_patch(dev_rect.size(), QImage::Format_ARGB32_Premultiplied);
            QImage backdrop_patch = canvas.copy(dev_rect);
            if (!src_patch.isNull() && !backdrop_patch.isNull()) {
              src_patch.setDevicePixelRatio(dpr);
              src_patch.fill(Qt::transparent);
              {
                QPainter sp(&src_patch);
                sp.setRenderHint(QPainter::Antialiasing, true);
                sp.translate(-static_cast<qreal>(dev_rect.x()) / dpr, -static_cast<qreal>(dev_rect.y()) / dpr);
                sp.setTransform(child_tf, true);
                sp.drawImage(QPointF(), sub);
              }
              blend_hsl_onto_qimage(backdrop_patch, src_patch, QPoint(0, 0), bm, p.opacity() * c->opacity);
              backdrop_patch.setDevicePixelRatio(dpr);
              p.save();
              p.resetTransform();
              p.setOpacity(1.0);
              p.setCompositionMode(QPainter::CompositionMode_Source);
              p.drawImage(QPointF(static_cast<qreal>(dev_rect.x()) / dpr, static_cast<qreal>(dev_rect.y()) / dpr),
                          backdrop_patch);
              p.restore();
            }
          }
        } else {
          p.save();
          p.translate(c->local.topLeft());
          if (has_tf) {
            const host::Affine2D a = c->transform.matrix(static_cast<float>(csz.width()), static_cast<float>(csz.height()));
            p.setTransform(QTransform(a.a, a.b, a.c, a.d, a.tx, a.ty), true);
          }
          p.setOpacity(p.opacity() * c->opacity);
          if (bm != NV_BLEND_MODE_NORMAL) p.setCompositionMode(qt_composition_mode(bm));
          p.drawImage(QPointF(), sub);
          p.restore();
        }
      } else {
        p.save();
        p.translate(c->local.topLeft());
        if (c->transform.has_transform_ops()) {
          const host::Affine2D a = c->transform.matrix(static_cast<float>(csz.width()), static_cast<float>(csz.height()));
          p.setTransform(QTransform(a.a, a.b, a.c, a.d, a.tx, a.ty), true);
        }
        paint_quick_subtree_into(canvas, p, *c, dpr, components);
        p.restore();
      }
    }
    p.restore();
  }
  if (v.parent != nullptr && components != nullptr &&
      (v.paint.active_paint & components->paint_foreground_mask()).any()) {
    paint_node_foreground(p, box, v.paint, components);
  }
  if (v.paint.visual.has_mask_image()) {
    apply_qt_mask_image(p, box, v.paint.visual.mask_image_bytes);
  }
}

}  // namespace

QImage rasterize_quick_subtree_image(const QuickNodeView& v, qreal dpr, const QtPaintRegistry* components) {
  const QSizeF size = v.local.size();
  if (!(size.width() > 0.0) || !(size.height() > 0.0)) return QImage();
  const QSize px(std::max(1, static_cast<int>(std::ceil(size.width() * dpr))),
                 std::max(1, static_cast<int>(std::ceil(size.height() * dpr))));
  QImage image(px, QImage::Format_ARGB32_Premultiplied);
  if (image.isNull()) return image;
  image.setDevicePixelRatio(dpr);
  image.fill(Qt::transparent);
  QPainter p(&image);
  p.setRenderHint(QPainter::Antialiasing, true);
  paint_quick_subtree_into(image, p, v, dpr, components);
  if (p.isActive()) p.end();
  return image;
}

void NvQtQuickItem::Impl::rasterize_dirty(qreal dpr) {
  for (QuickNodeView* v : sg_dirty_) {
    if (v != nullptr && (v != &root_ || quick_captures_subtree(root_) || root_.raster.captures_subtree)) {
      rasterize(*v, dpr);
    }
  }
}

void NvQtQuickItem::Impl::rasterize(QuickNodeView& v, qreal dpr) {
  QuickRaster& r = v.raster;
  if (r.generation == v.paint_generation && r.dpr == dpr) return;
  r.generation = v.paint_generation;
  r.dpr = dpr;
  if (&v == &root_) {
    v.local = QRectF(0.0, 0.0, config().width, config().height);
  }
  const QSizeF size = v.local.size();
  const bool empty = size.width() <= 0.0 || size.height() <= 0.0;
  const BoxVisual& visual = v.paint.visual;
  const bool prev_capture = r.captures_subtree;
  r.captures_subtree = !empty && quick_captures_subtree(v);
  if (r.captures_subtree != prev_capture) v.children_dirty = true;
  r.shadow = QImage();
  r.shadow_rect = QRectF();
  if (!empty && visual.has_outer_decoration()) {
    const QMarginsF m = outer_decoration_margins(visual);
    const QRectF area = QRectF(QPointF(), size).marginsAdded(m);
    ShadowCanvas c = shadow_canvas(area.size(), dpr);  // bounded; null when unallocatable
    if (!c.image.isNull()) {
      QPainter p(&c.image);
      p.setRenderHint(QPainter::Antialiasing, true);
      p.scale(c.scale, c.scale);
      const QRectF local(QPointF(m.left(), m.top()), size);
      paint_box_outer_shadows(p, local, visual);
      paint_outer_box_outline(p, QRectF(QPointF(), area.size()), local, visual);
      r.shadow_rect = c.logical_rect(area.topLeft());
      r.shadow = std::move(c.image);  // uploaded into `shadow_rect` (1:1 logical coverage)
    }
  }
  r.fade_overlay = QImage();
  if (!empty && v.scrollable && v.fading_edge_length > 0.0f) {
    qreal cw = size.width(), ch = size.height();
    for (const QuickNodeView* c : v.children) {
      cw = std::max(cw, c->local.right());
      ch = std::max(ch, c->local.bottom());
    }
    const bool ax = v.scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v.scroll_axes == NV_SCROLL_AXES_BOTH;
    const bool ay = v.scroll_axes == NV_SCROLL_AXES_VERTICAL || v.scroll_axes == NV_SCROLL_AXES_BOTH;
    const host::ScrollFadingStops stops = host::resolve_scroll_fading_stops(
        static_cast<float>(v.scroll.x()), static_cast<float>(v.scroll.y()),
        static_cast<float>(cw), static_cast<float>(ch),
        static_cast<float>(size.width()), static_cast<float>(size.height()), v.fading_edge_length, ax, ay);
    if (stops.x || stops.y) {
      QColor bg = root_.paint.visual.background;
      for (const QuickNodeView* a = &v; a != nullptr; a = a->parent) {
        if (a->paint.visual.background.alpha() > 0) { bg = a->paint.visual.background; break; }
      }
      if (bg.alpha() == 0) bg = Qt::white;
      const QRectF vp(QPointF(), size);
      r.fade_overlay = raster(size, dpr, [&](QPainter& p) {
        auto paint_axis = [&](const host::FadingEdgeStops& st, bool horiz) {
          QLinearGradient grad(vp.topLeft(), horiz ? vp.topRight() : vp.bottomLeft());
          for (int k = 0; k < 4; ++k) {
            QColor c = bg;
            c.setAlphaF(std::clamp(1.0 - static_cast<double>(st.alphas[k]), 0.0, 1.0) * bg.alphaF());
            grad.setColorAt(st.positions[k], c);
          }
          p.fillRect(vp, grad);
        };
        if (stops.y) paint_axis(*stops.y, false);
        if (stops.x) paint_axis(*stops.x, true);
      });
    }
  }
  if (r.captures_subtree) {
    r.solid = false;
    r.foreground = QImage();
    r.painted = rasterize_quick_subtree_image(v, dpr, &paint_components());
    return;
  }
  if (empty || &v == &root_ || v.paint.paints_only_background()) {
    r.painted = QImage();
    r.foreground = QImage();
    r.solid = !empty && &v != &root_ && visual.background.alpha() > 0;
    return;
  }
  r.solid = false;
  r.painted = raster(size, dpr, [&](QPainter& p) {
    paint_node(p, QRectF(QPointF(), size), v.paint, &paint_components());  // the raster is the cache
  });
  const bool has_fg = (v.paint.active_paint & paint_components().paint_foreground_mask()).any();
  if (has_fg) {
    r.foreground = raster(size, dpr, [&](QPainter& p) {
      paint_node_foreground(p, QRectF(QPointF(), size), v.paint, &paint_components());
    });
  } else {
    r.foreground = QImage();
  }
  if (v.paint.active_paint.any()) {
    ++stats_.componentRasterizations;
  } else {
    switch (v.paint.content) {
      case NodeContent::Text: ++stats_.textRasterizations; break;
      case NodeContent::None: ++stats_.boxRasterizations; break;
    }
  }
}

uint16_t NvQtQuickItem::Impl::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                               uint32_t index) const noexcept {
  if (const NvNodeRow* row = scene.row(index))
    if (auto* n = host->native_components_.native_for_slot(row->primary_slot)) return n->subtag(scene, tables, index);
  return 0u;
}

QuickNodeView* NvQtQuickItem::Impl::Adapter::adopt_mounted(uint32_t id, uint8_t primary_slot, QQuickItem* item,
                                                            QtQuickNativeViewComponent*) {
  auto* v = new QuickNodeView();
  v->id = id; v->primary_slot = primary_slot; v->native_item = item;
  if (item != nullptr && item->parentItem() == nullptr) item->setParentItem(host->owner_);
  return v;
}

QQuickItem* NvQtQuickItem::Impl::Adapter::detach_unmounted(uint32_t id, Handle& view) {
  QQuickItem* item = std::exchange(view->native_item, nullptr);
  if (item != nullptr) item->setParentItem(nullptr);
  destroy(id, view);
  return item;
}

void NvQtQuickItem::Impl::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables,
                                                     QuickNodeView*& v, uint32_t index) {
  if (v == nullptr) return;
  const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, index);
  host->update_record(*v, host::read_node(scene, tables, index, ts));
  if (v->native_item != nullptr) {
    v->native_item->setPosition(host->origin_of(*v));
    v->native_item->setSize(v->local.size());
    v->native_item->setVisible(v->visible);
    v->native_item->setOpacity(v->opacity);
  }
}

}  // namespace nv::qt
