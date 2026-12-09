// Qt host: `QPainter` flat draw-list rendering (all ops, pixels, clips, corrupt payloads, unbalanced
// clip stacks, HiDPI rasterization), `nv.canvas` nodes (resource bytes, generation-driven
// redraws, table detach), and the paired thin-client lifecycle.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/canvas/canvas.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#include <nv/canvas/testing/parity_96x96.hpp>
#include <nv/image/source.hpp>

#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
using namespace nv::canvas;
namespace h = nv::host;

#if NV_MOD_CANVAS
std::vector<uint8_t> scene_ops() {
  const DrawPoint line[] = {{0.0f, 18.0f}, {39.0f, 18.0f}};
  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(255, 255, 255))
      .fill_rect(0.0f, 0.0f, 10.0f, 10.0f, DrawColorRgba::rgb(255, 0, 0))
      .clip_rect(20.0f, 0.0f, 10.0f, 10.0f)
      .fill_rect(15.0f, 0.0f, 20.0f, 10.0f, DrawColorRgba::rgb(0, 0, 255))
      .restore_clip()
      .fill_circle(35.0f, 5.0f, 3.0f, DrawColorRgba::rgb(0, 255, 0))
      .stroke_polyline(line, 2.0f, DrawColorRgba::rgb(0, 0, 0));
  return e.finish();
}

void test_qpainter_renderer() {
  const std::vector<uint8_t> bytes = scene_ops();
  QImage img(40, 20, QImage::Format_ARGB32_Premultiplied);
  img.fill(Qt::transparent);
  {
    QPainter p(&img);
    const DrawListDecodeResult res = nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 40, 20), bytes);
    NV_CHECK(res.ok() && res.ops_decoded == 7u);
  }
  NV_CHECK(img.pixelColor(5, 5) == QColor(255, 0, 0));      // red rect
  NV_CHECK(img.pixelColor(17, 5) == QColor(255, 255, 255)); // blue clipped away
  NV_CHECK(img.pixelColor(25, 5) == QColor(0, 0, 255));     // blue inside the clip
  NV_CHECK(img.pixelColor(35, 5) == QColor(0, 255, 0));     // circle centre
  NV_CHECK(img.pixelColor(20, 18) == QColor(0, 0, 0));      // polyline

  // Draw lists are painted at the bounds' origin (a content box inset in its node).
  QImage offset(50, 30, QImage::Format_ARGB32_Premultiplied);
  offset.fill(Qt::transparent);
  {
    QPainter p(&offset);
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(10, 10, 40, 20), bytes).ok());
  }
  NV_CHECK(offset.pixelColor(15, 15) == QColor(255, 0, 0) && offset.pixelColor(5, 5).alpha() == 0);

  // Clear replaces pixels on an image device (translucent clear keeps no old color).
  DrawListEncoder translucent;
  translucent.clear(DrawColorRgba{0, 0, 0, 0});
  {
    QPainter p(&img);
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 40, 20), translucent.finish()).ok());
  }
  NV_CHECK(img.pixelColor(5, 5).alpha() == 0);

  // Corrupt payloads (truncated word stream & unaligned bytes): rejected before painting; painter state stays balanced.
  std::vector<uint8_t> bad = bytes;
  bad.resize(bad.size() - 4u);
  std::vector<uint8_t> unaligned = bytes;
  unaligned.pop_back();
  img.fill(Qt::white);
  {
    QPainter p(&img);
    p.save();
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 40, 20), bad).error == DrawListError::Truncated);
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 40, 20), unaligned).error == DrawListError::Unaligned);
    p.restore();
    // An unbalanced clip stack is unwound: drawing afterwards is unclipped.
    DrawListEncoder unbalanced;
    unbalanced.clip_rect(0.0f, 0.0f, 1.0f, 1.0f);
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 40, 20), unbalanced.finish()).ok());
    p.fillRect(QRect(0, 0, 40, 20), Qt::green);
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 0, 20), bytes).ok());  // zero-size: no-op
  }
  NV_CHECK(img.pixelColor(30, 15) == QColor(0, 255, 0) && img.pixelColor(5, 5) == QColor(0, 255, 0));
  const std::vector<uint8_t> empty;
  QImage scratch(4, 4, QImage::Format_ARGB32_Premultiplied);
  QPainter sp(&scratch);
  const DrawListDecodeResult none = nv::canvas_qt::paint_draw_list(sp, QRectF(0, 0, 4, 4), empty);
  NV_CHECK(none.ok() && none.ops_decoded == 0u);  // no payload: nothing to draw
  sp.end();

  // HiDPI rasterization: device pixels scale, logical size stays.
  const QImage hi = nv::canvas_qt::rasterize_draw_list(bytes, QSizeF(40, 20), 2.0);
  NV_CHECK(hi.width() == 80 && hi.height() == 40 && hi.devicePixelRatio() == 2.0);
  NV_CHECK(hi.pixelColor(10, 10) == QColor(255, 0, 0) && hi.pixelColor(70, 10) == QColor(0, 255, 0));
  NV_CHECK(nv::canvas_qt::rasterize_draw_list(bad, QSizeF(40, 20), 1.0).isNull());
  NV_CHECK(nv::canvas_qt::rasterize_draw_list(unaligned, QSizeF(40, 20), 1.0).isNull());
  NV_CHECK(nv::canvas_qt::rasterize_draw_list(bytes, QSizeF(0, 20), 1.0).isNull());
  NV_CHECK(nv::canvas_qt::rasterize_draw_list(bytes, QSizeF(std::nan(""), 20), 1.0).isNull());

  // 66 nested clips + 2 restores: overflow absorbs clips #65/#66 so clip #64 stays active.
  DrawListEncoder deep;
  deep.clear(DrawColorRgba::rgb(0, 0, 0));
  for (uint32_t i = 0u; i < kMaxClipDepth - 1u; ++i) deep.clip_rect(0.0f, 0.0f, 40.0f, 20.0f);
  deep.clip_rect(0.0f, 0.0f, 10.0f, 10.0f)
      .clip_rect(0.0f, 0.0f, 2.0f, 2.0f)
      .clip_rect(0.0f, 0.0f, 1.0f, 1.0f)
      .restore_clip()
      .restore_clip()
      .fill_rect(0.0f, 0.0f, 40.0f, 20.0f, DrawColorRgba::rgb(255, 0, 0))
      .restore_clip()
      .fill_rect(20.0f, 5.0f, 10.0f, 10.0f, DrawColorRgba::rgb(0, 0, 255));
  QImage deep_img(40, 20, QImage::Format_ARGB32_Premultiplied);
  deep_img.fill(Qt::transparent);
  {
    QPainter p(&deep_img);
    NV_CHECK(nv::canvas_qt::paint_draw_list(p, QRectF(0, 0, 40, 20), deep.finish()).ok());
  }
  NV_CHECK(deep_img.pixelColor(5, 5) == QColor(255, 0, 0));
  NV_CHECK(deep_img.pixelColor(35, 5) == QColor(0, 0, 0));
  NV_CHECK(deep_img.pixelColor(25, 10) == QColor(0, 0, 255));
}

std::vector<uint8_t> sparkline(DrawColorRgba bg, float y) {
  const DrawPoint pts[] = {{0.0f, y}, {10.0f, 2.0f}, {20.0f, y}};
  DrawListEncoder e;
  // Flat `u32`-word draw list (naturally 4-byte aligned for NV02 DefineResources).
  e.clear(bg)
      .clip_rect(0.0f, 0.0f, 120.0f, 40.0f)
      .stroke_polyline(pts, 1.5f, DrawColorRgba::rgb(37, 99, 235))
      .restore_clip()
      .fill_rect(0.0f, 0.0f, 2.0f, 2.0f, DrawColorRgba::rgb(37, 99, 235));
  return e.finish();
}

void test_canvas_nodes() {
  constexpr uint32_t kCanvas = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  size_node(w, kCanvas, 120.0f, 40.0f);
  w.set(kCanvas, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_points(10.0f));
  const std::vector<uint8_t> first = sparkline(DrawColorRgba::rgb(250, 250, 250), 10.0f);
  w.define_resource(5u, kDrawListKind, first);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 5u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 1u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(app.renders == 1u);
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kCanvas));
  NV_CHECK(node != nullptr && node->paint().active_paint.any() && node->size() == QSize(120, 40));
  NV_CHECK(node->content_box() == QRectF(10.0, 0.0, 110.0, 40.0));
  NV_CHECK(widget.componentRedrawCountForNodeId(kCanvas) == 1u);
  const QImage img = render(node);
  NV_CHECK(img.pixelColor(5, 20).alpha() == 0 && same_rgb(img.pixelColor(60, 30), 250, 250, 250));

  // New frame with an unrelated change: no redraw.
  w.set(kCanvas, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kCanvas) == 1u);
  // New draw list + generation: one redraw with the new bytes (the old resource released).
  const std::vector<uint8_t> second = sparkline(DrawColorRgba::rgb(0, 220, 40), 30.0f);
  w.define_resource(6u, kDrawListKind, second);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 6u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 2u);
  w.release_resource(5u);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kCanvas) == 2u);
  NV_CHECK(same_rgb(render(node).pixelColor(60, 30), 0, 220, 40));
  NV_CHECK(widget.nativeWidgetForNodeId(kCanvas) == node);
  // A corrupt draw list is kept but paints nothing (and does not crash the paint).
  std::vector<uint8_t> corrupt = second;
  corrupt.resize(corrupt.size() - 4u);  // truncate the last word while keeping 4-byte wire alignment
  w.define_resource(7u, kDrawListKind, corrupt);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 7u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 3u);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kCanvas) == 3u);
  NV_CHECK(same_rgb(render(node).pixelColor(60, 30), 1, 1, 1));  // only the node background
  // Detaching the canvas row turns the node back into a plain view.
  w.detach(kCanvas, NV_TABLE_CANVAS_DESC);
  flush(host);
  NV_CHECK(node->paint().active_paint.empty() && node->content() == NodeContent::None);
}

/// O(changed) sync contracts: moved-only nodes are repositioned (not updated) with their
/// geometry-derived content box (percent padding), and resources republished under the same id
/// reach exactly their users, while new ids carrying the same bytes do not redraw.
void test_moves_and_republished_resources() {
  constexpr uint32_t kBox = 2u, kTop = 3u, kText = 4u, kImg = 5u, kCanvas = 6u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);
  w.create(kBox);
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  w.create(kTop);
  size_node(w, kTop, 50.0f, 20.0f);
  w.set(kTop, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));
  const h::BoxShadow first_shadow[] = {{2.0f, 2.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false}};
  w.define_resource(80u, h::kBoxShadowsKind, h::encode_box_shadows(first_shadow));
  w.set(kTop, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 80u);
  text_node(w, kText, "moving text");
  w.set(kText, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_percent(10.0f));
  w.create(kImg);
  w.define_resource(60u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(png(4, 4, QColor(255, 0, 0))));
  w.set(kImg, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, 60u);
  size_node(w, kImg, 16.0f, 16.0f);
  w.create(kCanvas);
  size_node(w, kCanvas, 40.0f, 20.0f);
  const std::vector<uint8_t> lines = sparkline(DrawColorRgba::rgb(250, 250, 250), 10.0f);
  w.define_resource(70u, kDrawListKind, lines);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 70u);
  const uint32_t inner[] = {kTop, kText, kImg, kCanvas};
  w.set_children(kBox, inner);
  const uint32_t kids[] = {kBox};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const auto frame = [&](uint32_t id) { return dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(id)); };
  NV_CHECK(approx(frame(kText)->content_box().x(), 20.0, 0.01) && frame(kText)->width() == 200);

  // A wider container: only it is updated; the stretched text moves with a re-resolved padding.
  uint64_t updates = widget.reconcileUpdateCount(), moves = widget.reconcileMoveCount();
  w.set(kBox, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(300.0f));
  flush(host);
  NV_CHECK(widget.reconcileUpdateCount() == updates + 1u && widget.reconcileMoveCount() >= moves + 1u);
  NV_CHECK(frame(kText)->width() == 300 && approx(frame(kText)->content_box().x(), 30.0, 0.01));
  NV_CHECK(approx(frame(kText)->content_box().width(), 270.0, 0.01) && frame(kText)->text() == "moving text");
  // A taller first child: its later siblings move down, decoding nothing.
  const int img_y = frame(kImg)->y();
  const uint64_t redraws = widget.componentRedrawCountForNodeId(kCanvas);
  updates = widget.reconcileUpdateCount();
  moves = widget.reconcileMoveCount();
  w.set(kTop, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(40.0f));
  flush(host);
  NV_CHECK(widget.reconcileUpdateCount() == updates + 1u && widget.reconcileMoveCount() >= moves + 3u);
  NV_CHECK(frame(kImg)->y() == img_y + 20 && widget.componentRedrawCountForNodeId(kCanvas) == redraws);
  NV_CHECK(frame(kText)->text() == "moving text");

  // Same id, new bytes: plugin prepare_batch handles it directly with ZERO core node update!
  updates = widget.reconcileUpdateCount();
  const std::vector<uint8_t> bars = sparkline(DrawColorRgba::rgb(20, 180, 220), 30.0f);
  w.define_resource(70u, kDrawListKind, bars);
  flush(host);
  NV_CHECK(widget.reconcileUpdateCount() == updates && widget.componentRedrawCountForNodeId(kCanvas) == redraws + 1u);
  NV_CHECK(same_rgb(render(frame(kCanvas)).pixelColor(20, 10), 20, 180, 220));
  w.define_resource(60u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(png(4, 4, QColor(0, 0, 255))));
  flush(host);
#if NV_MOD_IMAGE
  NV_CHECK(same_rgb(render(frame(kImg)).pixelColor(4, 4), 0, 0, 255));
#endif
  const h::BoxShadow second_shadow[] = {{6.0f, 1.0f, 0.0f, 0.0f, h::rgba(0, 0, 0), false}};
  w.define_resource(80u, h::kBoxShadowsKind, h::encode_box_shadows(second_shadow));
  flush(host);
  NV_CHECK(frame(kTop)->visual().shadows.size() == 1u && frame(kTop)->visual().shadows[0].offset_x == 6.0f);
  // A new id with the bytes already shown: updated, not redrawn.
  w.define_resource(71u, kDrawListKind, bars);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 71u);
  w.release_resource(70u);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kCanvas) == redraws + 1u);
}

void test_canonical_96x96_parity() {
  using namespace nv::canvas::testing;
  const std::vector<uint8_t> dl = build_canonical_parity_96x96();
  NV_CHECK(dl.size() == kParityByteLen);

  auto sample_qimage = [](const QImage& img, int x, int y) -> std::array<uint8_t, 4> {
    const QColor c = img.pixelColor(x, y);
    return {
        static_cast<uint8_t>(c.red()),
        static_cast<uint8_t>(c.green()),
        static_cast<uint8_t>(c.blue()),
        static_cast<uint8_t>(c.alpha()),
    };
  };

  // 1. Direct `rasterize_draw_list` (QPainter offscreen QImage).
  const QImage direct = nv::canvas_qt::rasterize_draw_list(dl, QSizeF(kParityWidth, kParityHeight), 1.0);
  NV_CHECK(!direct.isNull() && direct.width() == kParityWidth && direct.height() == kParityHeight);
  std::string err;
  NV_CHECK(verify_canonical_parity_96x96([&](int x, int y) { return sample_qimage(direct, x, y); }, &err));

  // 2. Live `NvQtWidget` (`QtCanvasPaintComponent`) scene-to-QPainter parity.
  constexpr uint32_t kCanvas = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  size_node(w, kCanvas, static_cast<float>(kParityWidth), static_cast<float>(kParityHeight));
  w.define_resource(9u, kDrawListKind, dl);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 9u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 1u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kCanvas));
  NV_CHECK(node != nullptr && node->size() == QSize(kParityWidth, kParityHeight));
  const QImage live = render(node);
  NV_CHECK(verify_canonical_parity_96x96([&](int x, int y) { return sample_qimage(live, x, y); }, &err));
}
#endif

void test_paired_lifecycle() {
  NvQtWidget widget;
  QtHost& host = widget.host();
  std::string error;
  NV_CHECK(!host.connect_paired("not a uri", "token", &error) && !error.empty());
  NV_CHECK(!host.is_paired() && !host.is_loaded());
  // A well-formed endpoint connects in the background; nothing listens, so it never pairs.
  error.clear();
  if (host.connect_paired("nv://127.0.0.1:9", "token", &error)) {
    spin();
    NV_CHECK(!host.is_paired());
    host.disconnect_paired();
  }
  NV_CHECK(!host.is_paired());
  ScriptedApp app;
  app.w.create(1u);
  text_node(app.w, 2u, "local again");
  const uint32_t kids[] = {2u};
  app.w.set_children(1u, kids);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* t = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(2u));
  NV_CHECK(t != nullptr && t->text() == "local again");
}

}  // namespace

void test_canvas_zero_plugin_noop() {
  constexpr uint32_t kCanvas = 2u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  size_node(w, kCanvas, 60.0f, 20.0f);
  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(255, 0, 0));
  w.define_resource(5u, kDrawListKind, e.finish());
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 5u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  NvQtWidget widget;  // zero plugins registered
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kCanvas));
  NV_CHECK(node != nullptr && node->paint().active_paint.empty());
  NV_CHECK(widget.componentRedrawCountForNodeId(kCanvas) == 0u);
  NV_CHECK(render(node).pixelColor(10, 10).alpha() == 0);
}

void nv_test_qt_canvas_and_pair() {
  test_canvas_zero_plugin_noop();
#if NV_MOD_CANVAS
  test_qpainter_renderer();
  test_canvas_nodes();
  test_moves_and_republished_resources();
  test_canonical_96x96_parity();
#endif
  test_paired_lifecycle();
}
