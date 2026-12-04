// Qt Widgets `nve.svg`: the shared cross-host fixture painted through `QPainterPath`s (fill rules,
// true curves, round strokes, meet aspect, tint, hostile payloads) and live `nve.svg` nodes
// (content kind, tint / republish redraws, no spurious redraws, detach).
#include "NveQtWidgetInternal.hpp"
#include "nve_host_modules.generated.h"
#include "qt_test_helpers.hpp"

#include <nve/svg/svg.hpp>
#include <nve_svg_native_fixture.hpp>

#include <vector>

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace fixture = nve::svg::fixture;
namespace h = nve::host;

void test_foreground_paint_layer_above_children() {
  constexpr uint32_t kParent = 2u, kChild = 3u;
  static constexpr uint32_t kFgDefaults[1] = {0u};
  static constexpr uint8_t kFgEffects[1] = {0x02u};
  static constexpr char kFgName[] = "nve.test.qt_fg_overlay";
  static constexpr NveTableDesc kFgDesc = {
      h::xxh64(kFgName), h::xxh64("schema:nve.test.qt_fg_overlay:v1"), kFgName,
      static_cast<uint32_t>(sizeof(kFgName) - 1u), 1u, 1u << 1u, 1u, 0u, 0u, 0u,
      kFgDefaults, kFgEffects,
  };
  static constexpr h::FieldSpec kFgFlag = h::field(0u, 0u, 32u, NVE_FIELD_U32);
  struct GreenFgComp final : QtPaintComponent {
    uint64_t table_key() const noexcept override { return kFgDesc.key; }
    h::PaintLayer paint_layer() const noexcept override { return h::PaintLayer::Foreground; }
    bool is_modifier() const noexcept override { return true; }
    void prepare_batch(const h::SceneReader&, const h::SceneTables&, const h::TableReader&,
                       std::span<const uint32_t> dirty, std::span<const uint32_t>, std::span<const uint32_t>,
                       h::ResourceBinder&, h::ResourceLookup, h::PaintInvalidator inv, bool) override {
      for (uint32_t nid : dirty) inv.invalidate(nid);
    }
    bool paint(QtPaintContext& ctx, uint32_t, const NveLayoutRect& r) override {
      if (ctx.painter == nullptr) return false;
      ctx.painter->fillRect(QRectF(0.0, 0.0, r.width, r.height), QColor(0, 255, 0));
      return true;
    }
  };
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kParent);
  size_node(w, kParent, 80.0f, 80.0f);
  w.set(kParent, kFgDesc, kFgFlag, 1u);
  w.create(kChild);
  size_node(w, kChild, 80.0f, 80.0f);
  w.set(kChild, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 0));
  const uint32_t p_kids[] = {kChild};
  w.set_children(kParent, p_kids);
  const uint32_t r_kids[] = {kParent};
  w.set_children(1u, r_kids);

  NveQtWidget widget;
  NVE_CHECK(widget.host().register_paint_component(std::make_unique<GreenFgComp>()));
  NVE_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  QWidget* parent_w = widget.nativeWidgetForNodeId(kParent);
  NVE_CHECK(parent_w != nullptr);
  const QImage img = render(parent_w);
  const QColor px = img.pixelColor(40, 40);
  NVE_CHECK(px.red() == 0 && px.green() == 255 && px.blue() == 0);  // green Foreground over red child
}

void test_svg_zero_plugin_noop() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  size_node(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nve::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NveQtWidget widget;  // zero plugins registered
  NVE_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kSvg));
  NVE_CHECK(node != nullptr && node->paint().active_paint.empty());
  NVE_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 0u);
  NVE_CHECK(render(node).pixelColor(15, 15).alpha() == 0);
}

#if NVE_MOD_SVG
fixture::Rgba8 rgba8(const QColor& c) {
  return {static_cast<uint8_t>(c.red()), static_cast<uint8_t>(c.green()), static_cast<uint8_t>(c.blue()),
          static_cast<uint8_t>(c.alpha())};
}

QImage paint(std::span<const uint8_t> bytes, int w, int hgt, std::optional<uint32_t> tint, bool* drawn = nullptr) {
  QImage img(w, hgt, QImage::Format_ARGB32_Premultiplied);
  img.fill(Qt::transparent);
  QPainter p(&img);
  const bool ok = nve::svg_qt::paint_svg(p, QRectF(0, 0, w, hgt), bytes, tint);
  if (drawn != nullptr) *drawn = ok;
  return img;
}

void test_qpainter_fixture() {
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  bool drawn = false;
  const QImage square = paint(bytes, 100, 100, std::nullopt, &drawn);
  const auto at = [](const QImage& img) { return [&img](int x, int y) { return rgba8(img.pixelColor(x, y)); }; };
  NVE_CHECK(drawn && fixture::check_pixels(at(square), 0, false, "qpainter 100x100") == 0);
  const QImage wide = paint(bytes, 200, 100, std::nullopt);
  NVE_CHECK(fixture::check_pixels(at(wide), 50, false, "qpainter 200x100") == 0);
  NVE_CHECK(wide.pixelColor(20, 20).alpha() == 0 && wide.pixelColor(180, 20).alpha() == 0);
  const uint32_t tint = fixture::tint();
  const QImage tinted = paint(bytes, 100, 100, tint);
  NVE_CHECK(fixture::check_pixels(at(tinted), 0, true, "qpainter tint") == 0);
  const QImage doubled = paint(bytes, 200, 200, std::nullopt);
  NVE_CHECK(fixture::near_rgba8(rgba8(doubled.pixelColor(50, 117)), {0u, 0u, 0u, 153u}));
  NVE_CHECK(doubled.pixelColor(50, 127).alpha() == 0);

  std::vector<uint8_t> unknown = bytes;
  unknown[28] = 77u;
  for (const std::vector<uint8_t>& bad :
       {std::vector<uint8_t>{}, std::vector<uint8_t>(bytes.begin(), bytes.end() - 4), unknown}) {
    bool ok = true;
    const QImage img = paint(bad, 20, 20, std::nullopt, &ok);
    NVE_CHECK(!ok && img.pixelColor(10, 10).alpha() == 0);
  }
}

void test_svg_nodes() {
  constexpr uint32_t kSvg = 2u;
  const std::vector<uint8_t> bytes = fixture::picture_bytes();
  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kSvg);
  size_node(w, kSvg, 100.0f, 100.0f);
  w.define_resource(5u, nve::svg::kSvgPictureKind, bytes);
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_PICTURE, 5u);
  const uint32_t kids[] = {kSvg};
  w.set_children(1u, kids);

  NveQtWidget widget;
  QtHost& host = widget.host();
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  auto* node = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kSvg));
  NVE_CHECK(node != nullptr && node->paint().active_paint.any() && node->size() == QSize(100, 100));
  NVE_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 1u);
  const QImage img = render(node);
  const auto at = [](const QImage& i) { return [&i](int x, int y) { return rgba8(i.pixelColor(x, y)); }; };
  NVE_CHECK(fixture::check_pixels(at(img), 0, false, "qt widget") == 0);

  // Unrelated change: no redraw.
  w.set(kSvg, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_PADDING_LEFT, h::length_points(0.0f));
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 1u);
  // Tint: one redraw, painted in the tint.
  const uint32_t tint = fixture::tint();
  w.set(kSvg, NVE_TABLE_SVG_DESC, NVE_TABLE_SVG_TINT, tint);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 2u);
  const QImage tinted = render(node);
  NVE_CHECK(fixture::check_pixels(at(tinted), 0, true, "qt widget tint") == 0);
  // Same id republished with malformed bytes: one redraw, nothing painted.
  std::vector<uint8_t> broken = bytes;
  broken[28] = 99u;
  w.define_resource(5u, nve::svg::kSvgPictureKind, broken);
  flush(host);
  NVE_CHECK(widget.componentRedrawCountForNodeId(kSvg) == 3u);
  NVE_CHECK(render(node).pixelColor(15, 15).alpha() == 0);
  // Detaching the svg row turns the node back into a plain view.
  w.detach(kSvg, NVE_TABLE_SVG_DESC);
  flush(host);
  auto* plain = dynamic_cast<NveQtNodeWidget*>(widget.nativeWidgetForNodeId(kSvg));
  NVE_CHECK(plain != nullptr && plain->paint().active_paint.empty() && plain->content() == NodeContent::None);
}
#endif

}  // namespace

void nve_test_qt_svg() {
  test_foreground_paint_layer_above_children();
  test_svg_zero_plugin_noop();
#if NVE_MOD_SVG
  test_qpainter_fixture();
  test_svg_nodes();
#endif
}
