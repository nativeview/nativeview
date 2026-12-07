// GUI-thread rasterization of the Qt Quick records (`NvQtQuickItem::updatePolish`). Text
// shaping (`QTextLayout`, `QFontMetricsF`), font resolution, image decoding, and shadow blurs run
// here, never in `updatePaintNode`: with the threaded render loop that runs on the render thread,
// where Qt's font machinery is not safe to use. The render thread only uploads the images
// (SGBuilder.cpp).
#include <nv/qt/quick_internal.hpp>

#include <QFontMetricsF>
#include <QPainter>

#include <algorithm>
#include <cmath>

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

}  // namespace

void NvQtQuickItem::Impl::rasterize_dirty(qreal dpr) {
  for (QuickNodeView* v : sg_dirty_) {
    if (v != nullptr && v != &root_) rasterize(*v, dpr);
  }
}

void NvQtQuickItem::Impl::rasterize(QuickNodeView& v, qreal dpr) {
  QuickRaster& r = v.raster;
  if (r.generation == v.paint_generation && r.dpr == dpr) return;
  r.generation = v.paint_generation;
  r.dpr = dpr;
  const QSizeF size = v.local.size();
  const bool empty = size.width() <= 0.0 || size.height() <= 0.0;
  const BoxVisual& visual = v.paint.visual;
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
      paint_outer_shadows(p, local, visual.radius, visual.shadows);
      paint_outer_box_outline(p, QRectF(QPointF(), area.size()), local, visual);
      r.shadow_rect = c.logical_rect(area.topLeft());
      r.shadow = std::move(c.image);  // uploaded into `shadow_rect` (1:1 logical coverage)
    }
  }
  if (empty || v.paint.paints_only_background()) {
    r.painted = QImage();
    r.foreground = QImage();
    r.solid = !empty && visual.background.alpha() > 0;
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
