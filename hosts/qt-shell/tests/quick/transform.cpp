// Qt Quick host `nv.transform`: each node's `QSGTransformNode` composes the reference matrix
// (`T(origin) * T(translate) * S(scale) * R(rotate) * T(-origin)`) over its box, children follow
// their parent's matrix, picking inverse-maps through it, and an identity row restores the box.
#include <nv/qt/quick_internal.hpp>
#include <nv/generated/nv_mask_image.generated.hpp>
#include "helpers.hpp"

#include <bit>
#include <cstring>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void place(h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height, uint32_t rgba) {
  size_node(w, id, width, height);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
  w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, rgba);
}

void test_quick_paints_and_picks_through_transforms() {
  constexpr uint32_t kSpin = 2u, kScaled = 3u, kDot = 4u, kMoved = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(240, 240, 240));
  w.create(kSpin);
  place(w, kSpin, 40.0f, 40.0f, 80.0f, 40.0f, h::rgba(220, 38, 38));
  w.set_f32(kSpin, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  w.create(kScaled);
  place(w, kScaled, 200.0f, 40.0f, 40.0f, 40.0f, h::rgba(22, 163, 74));
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 2.0f);
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 2.0f);
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_X, 0.0f);
  w.set_f32(kScaled, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_Y, 0.0f);
  w.create(kDot);
  place(w, kDot, 20.0f, 20.0f, 10.0f, 10.0f, h::rgba(255, 255, 255));
  const uint32_t dot[] = {kDot};
  w.set_children(kScaled, dot);
  w.create(kMoved);
  place(w, kMoved, 40.0f, 150.0f, 40.0f, 40.0f, h::rgba(37, 99, 235));
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 100.0f);
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_Y, 10.0f);
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_Y, 0.5f);
  w.set_f32(kMoved, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ORIGIN_Y, 1.0f);
  const uint32_t kids[] = {kSpin, kScaled, kMoved};
  w.set_children(1u, kids);

  QuickHarness q(QSize(320, 240));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(item.nodeRect(kSpin) == QRectF(40, 40, 80, 40));  // layout boxes ignore transforms

  QImage img = q.grab();
  const auto is = [&](int x, int y, int r, int g, int b) { return same_rgb(img.pixelColor(x, y), r, g, b, 6); };
  NV_CHECK(is(80, 30, 220, 38, 38) && is(80, 90, 220, 38, 38));       // rotated 90deg about (80, 60)
  NV_CHECK(is(50, 60, 240, 240, 240) && is(110, 60, 240, 240, 240));  // ...off its layout box
  NV_CHECK(is(270, 110, 22, 163, 74) && is(225, 65, 22, 163, 74));    // scale(2) about the corner
  NV_CHECK(is(250, 90, 255, 255, 255));                               // the child rides along
  NV_CHECK(is(160, 190, 37, 99, 235) && is(160, 175, 240, 240, 240) && is(60, 170, 240, 240, 240));
  // Picking follows the paint.
  NV_CHECK(item.hitTestNode(QPointF(80, 30)) == kSpin);
  NV_CHECK(item.hitTestNode(QPointF(50, 60)) != kSpin);
  NV_CHECK(item.hitTestNode(QPointF(250, 90)) == kDot);
  NV_CHECK(item.hitTestNode(QPointF(160, 190)) == kMoved && item.hitTestNode(QPointF(60, 170)) != kMoved);

  // Identity rows restore the layout box.
  w.set_f32(kSpin, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  flush(item.host());
  img = q.grab();
  NV_CHECK(is(50, 60, 220, 38, 38) && is(80, 30, 240, 240, 240));
  NV_CHECK(item.hitTestNode(QPointF(50, 60)) == kSpin);
}

void test_quick_hit_outset_priority_and_clipping() {
  constexpr uint32_t kCard = 2u, kSib = 3u, kBtn = 4u, kClip = 5u, kClipped = 6u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  const auto outset = [&](uint32_t id, uint8_t px) {
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_TOP, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_RIGHT, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_BOTTOM, px);
    w.set(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_HIT_OUTSET_LEFT, px);
  };
  w.create(1u);
  w.create(kCard);
  place(w, kCard, 20.0f, 20.0f, 200.0f, 120.0f, h::rgba(240, 240, 240));
  w.create(kSib);
  place(w, kSib, 40.0f, 40.0f, 16.0f, 16.0f, h::rgba(200, 200, 200));
  subscribe(w, kSib, {NV_INTERACTION_EVENT_PRESS});
  w.create(kBtn);
  place(w, kBtn, 60.0f, 40.0f, 16.0f, 16.0f, h::rgba(37, 99, 235));
  subscribe(w, kBtn, {NV_INTERACTION_EVENT_PRESS});
  outset(kBtn, 12u);
  w.create(kClip);
  place(w, kClip, 240.0f, 20.0f, 40.0f, 40.0f, h::rgba(230, 230, 230));
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  w.create(kClipped);
  place(w, kClipped, 0.0f, 0.0f, 12.0f, 12.0f, h::rgba(22, 163, 74));
  outset(kClipped, 10u);
  const uint32_t root_kids[] = {kCard, kClip};
  const uint32_t card_kids[] = {kSib, kBtn};
  const uint32_t clip_kids[] = {kClipped};
  w.set_children(1u, root_kids);
  w.set_children(kCard, card_kids);
  w.set_children(kClip, clip_kids);

  QuickHarness q(QSize(400, 300));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(item.hitTestNode(QPointF(104, 68)) == kBtn);
  NV_CHECK(item.hitTestNode(QPointF(78, 68)) == kBtn);
  NV_CHECK(item.hitTestNode(QPointF(72, 68)) == kSib);   // sibling real box beats btn's ring
  NV_CHECK(item.hitTestNode(QPointF(110, 68)) == kCard);
  NV_CHECK(item.hitTestNode(QPointF(258, 26)) == kClipped);
  NV_CHECK(item.hitTestNode(QPointF(235, 26)) == 0u);    // clipped by overflow: hidden
}

void test_quick_nested_hsl_blend_preserves_clip_and_sibling() {
  // Nested HSL-blended child inside a translated + rounded-clipped container followed by a sibling:
  // proves `paint_quick_subtree_into` keeps QPainter's save stack, ancestor transform, and rounded
  // clip intact across HSL compositing (no `p.end()`/`p.begin()`), and verifies case-insensitive
  // `DATA:image/png;BASE64,...` mask decoding.
  constexpr uint32_t kOuter = 2u, kHsl = 3u, kAfter = 4u, kMasked = 5u;
  constexpr uint32_t kMaskRes = 88u;
  // 1x1 50%-alpha PNG (alpha=127) in uppercase `DATA:...;BASE64,...` prefix.
  constexpr std::string_view kDataUri =
      "DATA:image/png;BASE64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==";
  std::vector<uint8_t> mask_bytes;
  auto push_u32 = [&](uint32_t v) {
    for (uint32_t s = 0u; s < 32u; s += 8u) mask_bytes.push_back(static_cast<uint8_t>(v >> s));
  };
  push_u32(static_cast<uint32_t>(NV_MASK_IMAGE_TAG_IMAGE) | (static_cast<uint32_t>(NV_MASK_MODE_ALPHA) << 8u));
  push_u32(static_cast<uint32_t>(kDataUri.size()));
  mask_bytes.insert(mask_bytes.end(), kDataUri.begin(), kDataUri.end());
  while ((mask_bytes.size() & 3u) != 0u) mask_bytes.push_back(0u);

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.define_resource(kMaskRes, h::kMaskImageKind, mask_bytes);
  w.create(1u);
  w.set(1u, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 255, 255));

  // Translated (20, 10) + rounded-clipped container: painted rect is (60, 40) .. (220, 180).
  w.create(kOuter);
  place(w, kOuter, 40.0f, 30.0f, 160.0f, 140.0f, h::rgba(200, 100, 50));
  w.set_f32(kOuter, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 20.0f);
  w.set_f32(kOuter, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_Y, 10.0f);
  w.set_f32(kOuter, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 30.0f);
  w.set(kOuter, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kOuter, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);

  // Child 0: HSL `Color` blend over orange parent, covering top-left rounded corner too.
  w.create(kHsl);
  place(w, kHsl, 0.0f, 0.0f, 80.0f, 140.0f, h::rgba(0, 0, 255));
  w.set(kHsl, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_MIX_BLEND_MODE, NV_BLEND_MODE_COLOR);

  // Child 1 (drawn AFTER HSL child): solid green covering top-right rounded corner.
  w.create(kAfter);
  place(w, kAfter, 90.0f, 0.0f, 70.0f, 140.0f, h::rgba(34, 197, 94));

  // Separate sibling with case-insensitive `DATA:image/png;BASE64,...` opaque mask.
  w.create(kMasked);
  place(w, kMasked, 240.0f, 40.0f, 40.0f, 40.0f, h::rgba(220, 38, 38));
  w.set(kMasked, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_MASK_IMAGE, kMaskRes);

  const uint32_t outer_kids[] = {kHsl, kAfter};
  w.set_children(kOuter, outer_kids);
  const uint32_t root_kids[] = {kOuter, kMasked};
  w.set_children(1u, root_kids);

  QuickHarness q(QSize(320, 240));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  const QImage img = q.grab();
  const auto is = [&](int x, int y, int r, int g, int b) { return same_rgb(img.pixelColor(x, y), r, g, b, 8); };

  // Ancestor transform held: untransformed left edge (45, 50) stays root white.
  NV_CHECK(is(45, 50, 255, 255, 255));
  // Rounded clip held for HSL child at top-left corner (62, 42) of translated box (60, 40).
  NV_CHECK(is(62, 42, 255, 255, 255));
  // HSL `Color(blue, orange)` at (100, 110): blue hue/saturation at orange's luminance (~0.48),
  // so B > R and B > G, and clearly lifted above pure (0, 0, 255)'s zero R/G channels.
  const QColor blended = img.pixelColor(100, 110);
  NV_CHECK(blended.blue() > 220 && blended.red() > 70 && blended.red() < 150 && blended.green() > 70 &&
           blended.green() < 150);
  // Post-HSL sibling `kAfter` painted at exact transformed location (180, 110) with green.
  NV_CHECK(is(180, 110, 34, 197, 94));
  // Rounded clip ALSO stayed intact for `kAfter` at top-right corner (218, 42).
  NV_CHECK(is(218, 42, 255, 255, 255));
  // Case-insensitive `DATA:...;BASE64,...` 50%-alpha PNG masked red (220,38,38) over white -> ~(237,146,146).
  NV_CHECK(is(260, 60, 237, 146, 146));
}

class TestQuickNativeBox final : public QtQuickNativeViewComponent {
 public:
  explicit TestQuickNativeBox(uint64_t key) : key_(key) {}
  uint64_t table_key() const noexcept override { return key_; }
  void mount_batch(QtQuickSyncContext& ctx, const h::SceneReader&, const h::SceneTables&,
                   std::span<h::MountItem<QQuickItem*>> items, h::ResourceLookup) override {
    for (auto& it : items) {
      last_item = new QQuickItem(ctx.root_item);
      last_item->setVisible(true);
      *it.handle = last_item;
    }
  }
  void sync_batch(QtQuickSyncContext&, const h::SceneReader&, const h::SceneTables&,
                  const h::TableReader&, std::span<const h::SyncItem<QQuickItem*>>,
                  std::span<const uint32_t>) override {}
  void unmount_batch(QtQuickSyncContext&, std::span<h::UnmountItem<QQuickItem*>> items) override {
    for (auto& it : items) {
      if (last_item == it.handle) last_item = nullptr;
    }
  }
  void clear() noexcept override { last_item = nullptr; }
  QQuickItem* last_item = nullptr;

 private:
  uint64_t key_;
};

void test_quick_native_item_follows_ancestor_transforms() {
  constexpr uint32_t kAncestor = 2u, kNative = 3u;
  static constexpr uint32_t kCompDefaults[1] = {0u};
  static constexpr uint8_t kCompEffects[1] = {0x04u};
  static constexpr char kCompName[] = "nv.test.quick_native_tf";
  constexpr uint64_t kCompKey = h::Key64::of(kCompName).value;
  constexpr NvTableDesc kCompDesc{
      kCompKey, kCompKey, kCompName, static_cast<uint32_t>(sizeof(kCompName) - 1u),
      1u, 2u, 1u, 120u, 0u, 0u, kCompDefaults, kCompEffects,
  };
  constexpr NvFieldSpec kCompFlag{0u, 0u, 1u, NV_FIELD_BOOL, NV_OPT_REQUIRED, 0xFFu, 0xFFu, 0u};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kAncestor);
  place(w, kAncestor, 20.0f, 20.0f, 80.0f, 40.0f, h::rgba(240, 240, 240));
  w.set_f32(kAncestor, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 100.0f);
  w.set_f32(kAncestor, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 90.0f);
  w.create(kNative);
  place(w, kNative, 10.0f, 5.0f, 60.0f, 30.0f, h::rgba(37, 99, 235));
  w.set(kNative, kCompDesc, kCompFlag, 1u);
  const uint32_t anc_kids[] = {kNative};
  w.set_children(kAncestor, anc_kids);
  const uint32_t root_kids[] = {kAncestor};
  w.set_children(1u, root_kids);

  QuickHarness q(QSize(320, 240));
  ProbeItem& item = *q.item;
  auto comp = std::make_unique<TestQuickNativeBox>(kCompKey);
  TestQuickNativeBox* comp_ptr = comp.get();
  NV_CHECK(item.host().register_quick_native_component(std::move(comp)));
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(comp_ptr->last_item != nullptr);

  // Ancestor (20..100, 20..60) translated +100 X and rotated 90deg about its center (60, 40) ->
  // center maps to (160, 40). Native child (10..70, 5..35 inside ancestor) center (30, 15) maps to (160, 40),
  // and its top-left (0, 0) (ancestor local 10, 5 -> delta (-30, -15) from center) rotates 90deg CW to (+15, -30) -> (175, 10).
  QQuickItem* native_item = comp_ptr->last_item;
  NV_CHECK(native_item->isVisible());
  const QPointF center_in_surface = native_item->mapToItem(&item, QPointF(30.0, 15.0));
  const QPointF tl_in_surface = native_item->mapToItem(&item, QPointF(0.0, 0.0));
  NV_CHECK(approx(center_in_surface.x(), 160.0, 0.5) && approx(center_in_surface.y(), 40.0, 0.5));
  NV_CHECK(approx(tl_in_surface.x(), 175.0, 0.5) && approx(tl_in_surface.y(), 10.0, 0.5));

  // Changing ancestor transform to pure translation updates position cleanly and resets matrix transform.
  w.set_f32(kAncestor, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
  w.set_f32(kAncestor, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, 50.0f);
  flush(item.host());
  const QPointF tl_trans = native_item->mapToItem(&item, QPointF(0.0, 0.0));
  NV_CHECK(approx(tl_trans.x(), 80.0, 0.5) && approx(tl_trans.y(), 25.0, 0.5));

  // Singular zero scale hides the native item.
  w.set_f32(kAncestor, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_SCALE_X, 0.0f);
  flush(item.host());
  NV_CHECK(!native_item->isVisible());
}

}  // namespace

void nv_test_qt_quick_transform() {
  test_quick_paints_and_picks_through_transforms();
  test_quick_hit_outset_priority_and_clipping();
  test_quick_nested_hsl_blend_preserves_clip_and_sibling();
  test_quick_native_item_follows_ancestor_transforms();
}
