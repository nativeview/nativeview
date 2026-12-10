// Qt Widgets `nv.svg`: the shared cross-host fixture painted through `QPainterPath`s (fill rules,
// true curves, round strokes, meet aspect, tint, hostile payloads) and live `nv.svg` nodes
// (content kind, tint / republish redraws, no spurious redraws, detach).
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/svg/svg.hpp>
#include <nv/svg/testing/illustration_fixture.hpp>
#include <nv/svg/testing/native_fixture.hpp>

#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace fixture = nv::svg::fixture;
namespace h = nv::host;

void test_foreground_paint_layer_above_children() {
  constexpr uint32_t kParent = 2u, kChild = 3u;
  static constexpr uint32_t kFgDefaults[1] = {0u};
  static constexpr uint8_t kFgEffects[1] = {0x02u};
  static constexpr char kFgName[] = "nv.test.qt_fg_overlay";
  static constexpr NvTableDesc kFgDesc = {
      h::xxh64(kFgName), h::xxh64("schema:nv.test.qt_fg_overlay:v1"), kFgName,
      static_cast<uint32_t>(sizeof(kFgName) - 1u), 1u, 1u << 1u, 1u, 0u, 0u, 0u,
      kFgDefaults, kFgEffects,
  };
  static constexpr h::FieldSpec kFgFlag = h::field(0u, 0u, 32u, NV_FIELD_U32);
  struct GreenFgComp final : QtPaintComponent {
    uint64_t table_key() const noexcept override { return kFgDesc.key; }
    h::PaintLayer paint_layer() const noexcept override { return h::PaintLayer::Foreground; }
    bool is_modifier() const noexcept override { return true; }
    void prepare_batch(const h::SceneReader&, const h::SceneTables&, const h::TableReader&,
                       std::span<const uint32_t> dirty, std::span<const uint32_t>, std::span<const uint32_t>,
                       h::ResourceBinder&, h::ResourceLookup, h::PaintInvalidator inv, bool) override {
      for (uint32_t nid : dirty) inv.invalidate(nid);
    }
    bool paint(QtPaintContext& ctx, uint32_t, const NvLayoutRect& r) override {
      if (ctx.painter == nullptr) return false;
      ctx.painter->fillRect(QRectF(0.0, 0.0, r.width, r.height), QColor(0, 255, 0));
      return true;
    }
  };
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  size_node(w, kParent, 80.0f, 80.0f);
  w.set(kParent, kFgDesc, kFgFlag, 1u);
  w.create(kChild);
  size_node(w, kChild, 80.0f, 80.0f);
  w.set(kChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  const uint32_t p_kids[] = {kChild};
  w.set_children(kParent, p_kids);
  const uint32_t r_kids[] = {kParent};
  w.set_children(1u, r_kids);

  NvQtWidget widget;
  NV_CHECK(widget.host().register_paint_component(std::make_unique<GreenFgComp>()));
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  QWidget* parent_w = widget.nativeWidgetForNodeId(kParent);
  NV_CHECK(parent_w != nullptr);
  const QImage img = render(parent_w);
  const QColor px = img.pixelColor(40, 40);
  NV_CHECK(px.red() == 0 && px.green() == 255 && px.blue() == 0);  // green Foreground over red child
}

void test_svg_zero_plugin_noop() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  size_node(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NvQtWidget widget;  // zero plugins registered
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kSvg));
  NV_CHECK(node != nullptr && node->paint().active_paint.empty());
  NV_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 0u);
  NV_CHECK(render(node).pixelColor(15, 15).alpha() == 0);
}

#if NV_MOD_SVG
fixture::Rgba8 rgba8(const QColor& c) {
  return {static_cast<uint8_t>(c.red()), static_cast<uint8_t>(c.green()), static_cast<uint8_t>(c.blue()),
          static_cast<uint8_t>(c.alpha())};
}

QImage paint(std::span<const uint8_t> bytes, int w, int hgt, std::optional<uint32_t> tint, bool* drawn = nullptr) {
  QImage img(w, hgt, QImage::Format_ARGB32_Premultiplied);
  img.fill(Qt::transparent);
  QPainter p(&img);
  const bool ok = nv::svg_qt::paint_svg(p, QRectF(0, 0, w, hgt), bytes, tint);
  if (drawn != nullptr) *drawn = ok;
  return img;
}

void test_qpainter_fixture() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  bool drawn = false;
  const QImage square = paint(bytes, 100, 100, std::nullopt, &drawn);
  const auto at = [](const QImage& img) { return [&img](int x, int y) { return rgba8(img.pixelColor(x, y)); }; };
  NV_CHECK(drawn && fixture::check_pixels(at(square), 0, false, "qpainter 100x100") == 0);
  const QImage wide = paint(bytes, 200, 100, std::nullopt);
  NV_CHECK(fixture::check_pixels(at(wide), 50, false, "qpainter 200x100") == 0);
  NV_CHECK(wide.pixelColor(20, 20).alpha() == 0 && wide.pixelColor(180, 20).alpha() == 0);
  const uint32_t tint = fixture::tint();
  const QImage tinted = paint(bytes, 100, 100, tint);
  NV_CHECK(fixture::check_pixels(at(tinted), 0, true, "qpainter tint") == 0);
  const QImage doubled = paint(bytes, 200, 200, std::nullopt);
  NV_CHECK(fixture::near_rgba8(rgba8(doubled.pixelColor(50, 117)), {0u, 0u, 0u, 153u}));
  NV_CHECK(doubled.pixelColor(50, 127).alpha() == 0);

  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 77u;
  for (const std::vector<uint8_t>& bad :
       {std::vector<uint8_t>{}, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), unknown}) {
    bool ok = true;
    const QImage img = paint(bad, 20, 20, std::nullopt, &ok);
    NV_CHECK(!ok && img.pixelColor(10, 10).alpha() == 0);
  }
}

void test_svg_nodes() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  size_node(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nv::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NvQtWidget widget;
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kSvg));
  NV_CHECK(node != nullptr && node->paint().active_paint.any() && node->size() == QSize(100, 100));
  NV_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 1u);
  const QImage img = render(node);
  const auto at = [](const QImage& i) { return [&i](int x, int y) { return rgba8(i.pixelColor(x, y)); }; };
  NV_CHECK(fixture::check_pixels(at(img), 0, false, "qt widget") == 0);

  // Unrelated change: no redraw.
  w.set(kSvg, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_LEFT, h::length_points(0.0f));
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 1u);
  // Tint: one redraw, painted in the tint.
  const uint32_t tint = fixture::tint();
  w.set(kSvg, NV_TABLE_SVG_DESC, NV_TABLE_SVG_TINT, tint);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 2u);
  const QImage tinted = render(node);
  NV_CHECK(fixture::check_pixels(at(tinted), 0, true, "qt widget tint") == 0);
  // Same id republished with malformed bytes: one redraw, nothing painted.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nv::svg::kSvgPictureKind, broken);
  flush(host);
  NV_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 3u);
  NV_CHECK(render(node).pixelColor(15, 15).alpha() == 0);
  // Detaching the svg row turns the node back into a plain view.
  w.detach(kSvg, NV_TABLE_SVG_DESC);
  flush(host);
  auto* plain = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kSvg));
  NV_CHECK(plain != nullptr && plain->paint().active_paint.empty() && plain->content() == NodeContent::None);
}

void test_qpainter_illustration_subset() {
  const auto px = [](const QImage& img, int x, int y) { return rgba8(img.pixelColor(x, y)); };

  bool ok = false;
  const QImage grad = paint(fixture::linear_and_radial_gradient_bytes(), 100, 100, std::nullopt, &ok);
  NV_CHECK(ok);
  NV_CHECK(px(grad, 2, 20).r >= 240u && px(grad, 2, 20).b <= 15u);
  NV_CHECK(std::abs(int(px(grad, 50, 20).r) - 128) <= 8 && std::abs(int(px(grad, 50, 20).b) - 128) <= 8);
  NV_CHECK(px(grad, 98, 20).b >= 240u && px(grad, 98, 20).r <= 15u);
  NV_CHECK(px(grad, 50, 77).g >= 240u && px(grad, 50, 77).r <= 15u);
  NV_CHECK(px(grad, 50, 95).r >= 230u && px(grad, 50, 95).g >= 230u);

  const QImage dash = paint(fixture::dashed_stroke_bytes(), 100, 100, std::nullopt, &ok);
  NV_CHECK(ok);
  NV_CHECK(px(dash, 10, 20).r >= 250u && px(dash, 30, 20).a == 0u && px(dash, 50, 20).r >= 250u);
  NV_CHECK(px(dash, 10, 50).a == 0u && px(dash, 30, 50).g >= 250u);
  NV_CHECK(px(dash, 10, 80).b >= 250u && px(dash, 30, 80).b >= 250u);

  const QImage clip = paint(fixture::evenodd_clip_bytes(), 100, 100, std::nullopt, &ok);
  NV_CHECK(ok);
  NV_CHECK(px(clip, 20, 20).r >= 250u && px(clip, 50, 50).a == 0u && px(clip, 95, 95).a == 0u &&
           px(clip, 4, 4).b >= 250u);

  const QImage op = paint(fixture::isolated_opacity_layer_bytes(), 100, 100, std::nullopt, &ok);
  NV_CHECK(ok);
  NV_CHECK(std::abs(int(px(op, 50, 50).a) - 128) <= 4 && std::abs(int(px(op, 20, 20).a) - 128) <= 4);

  const QImage fx = paint(fixture::blur_and_shadow_bytes(), 200, 100, std::nullopt, &ok);
  NV_CHECK(ok);
  NV_CHECK(px(fx, 50, 50).b >= 240u && px(fx, 73, 50).a > 15u && px(fx, 73, 50).a < 230u && px(fx, 5, 5).a == 0u);
  NV_CHECK(px(fx, 140, 40).r >= 245u && px(fx, 165, 65).g >= 200u && px(fx, 165, 65).a >= 150u &&
           px(fx, 114, 14).a == 0u);
}
#endif

}  // namespace

void nv_test_qt_svg() {
  test_foreground_paint_layer_above_children();
  test_svg_zero_plugin_noop();
#if NV_MOD_SVG
  test_qpainter_fixture();
  test_qpainter_illustration_subset();
  test_svg_nodes();
#endif
}
