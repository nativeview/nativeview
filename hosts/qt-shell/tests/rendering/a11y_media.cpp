// Qt Widgets host: accessibility through `QAccessible` (roles, names, descriptions, states,
// values, heading levels, press actions, change events), images (data URL, inline bytes, file
// URL, invalid, LRU cache hits, fit, tint), box visuals (border, radius, opacity, outer / inset
// shadows), inherited typography, visibility, z-index restacking, rounded clipping, and removal.
#include <nv/qt/widget_internal.hpp>
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/core_resources.hpp>
#include <nv/host/testing/scratch_dir.hpp>
#include <nv/image/source.hpp>
#if NV_MOD_IMAGE
#include <nv/assets/file.hpp>
#endif

#include <QAccessible>
#include <QGraphicsOpacityEffect>

#include <filesystem>
#include <fstream>
#include <vector>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

constexpr uint32_t kColumn = 2u, kHeading = 3u, kCheck = 4u, kDisabled = 5u, kSlider = 6u, kImgUrl = 7u,
                   kImgBytes = 8u, kImgFile = 9u, kImgBad = 10u, kImgTint = 11u, kHidden = 12u, kLow = 13u,
                   kHigh = 14u, kClip = 15u, kClipChild = 16u;

void a11y(h::Nv02Writer& w, uint32_t id, uint32_t role, std::string_view label) {
  w.set(id, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, role);
  if (!label.empty()) (void)w.set_str(id, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, label);
}

void image(h::Nv02Writer& w, uint32_t id, uint32_t res, std::span<const uint8_t> src, std::string_view alt) {
  w.create(id);
  w.define_resource(res, nv::image::kImageSrcKind, src);
  w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, res);
  if (!alt.empty()) (void)w.set_str(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, alt);
  size_node(w, id, 32.0f, 16.0f);
}

/// Records accessibility events posted for the host's widgets.
std::vector<QAccessible::Event> g_events;
void record_update(QAccessibleEvent* event) { g_events.push_back(event->type()); }
void record_root(QObject*) {}

void test_a11y_images_and_visuals() {
  const nv::host::testing::ScratchDir scratch("nv-qt-image");
  const std::string tmp = scratch.file("image.png");
  const std::vector<uint8_t> red = png(4, 3, QColor(255, 0, 0));
  {
    std::ofstream out(tmp, std::ios::binary);
    out.write(reinterpret_cast<const char*>(red.data()), static_cast<std::streamsize>(red.size()));
  }

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kColumn);
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_STYLE, NV_FONT_STYLE_ITALIC);
  (void)w.set_text_res(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_FAMILY, 901u, "Courier");
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, NV_TEXT_DECORATION_UNDERLINE);
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(200, 0, 0));

  text_node(w, kHeading, "Settings and more settings that will not fit");
  a11y(w, kHeading, NV_ARIA_ROLE_HEADING, "");
  w.set(kHeading, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LEVEL, 2u);
  w.set(kHeading, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_MAX_LINES, 1u);
  w.set(kHeading, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_ALIGN, NV_TEXT_ALIGN_CENTER);

  w.create(kCheck);
  a11y(w, kCheck, NV_ARIA_ROLE_CHECKBOX, "Agree");
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_HINT, "Accept the terms");
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_KEY_SHORTCUTS, "Control+Shift+A");
  w.set(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_CHECKED, NV_ARIA_TRI_STATE_TRUE);
  subscribe(w, kCheck, {NV_INTERACTION_EVENT_PRESS});
  w.set(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  w.set(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(0, 255, 0));
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 3.0f);
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 6.0f);
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f);
  const h::BoxShadow shadows[] = {{4.0f, 6.0f, 8.0f, 1.0f, h::rgba(0, 0, 0, 128), false},
                                  {0.0f, 0.0f, 2.0f, 0.0f, h::rgba(255, 255, 0, 255), true}};
  w.define_resource(50u, h::kBoxShadowsKind, h::encode_box_shadows(shadows));
  w.set(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 50u);
  size_node(w, kCheck, 60.0f, 30.0f);

  w.create(kDisabled);
  a11y(w, kDisabled, NV_ARIA_ROLE_BUTTON, "Disabled");
  subscribe(w, kDisabled, {NV_INTERACTION_EVENT_PRESS});
  w.set_bool(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  size_node(w, kDisabled, 20.0f, 20.0f);

  w.create(kSlider);
  a11y(w, kSlider, NV_ARIA_ROLE_SLIDER, "Volume");
  w.set_f32(kSlider, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_VALUE_NOW, 30.0f);
  w.set_f32(kSlider, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_VALUE_MIN, 0.0f);
  w.set_f32(kSlider, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_VALUE_MAX, 100.0f);
  size_node(w, kSlider, 20.0f, 20.0f);

  const std::string url = data_url(png(2, 2, QColor(0, 255, 0)));
  image(w, kImgUrl, 60u, nv::image::encode_image_url(url), "Logo");
  w.set(kImgUrl, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, NV_IMAGE_FIT_CONTAIN);
  image(w, kImgBytes, 61u, nv::image::encode_image_bytes(red), "");
  image(w, kImgFile, 62u, nv::image::encode_image_url("file://" + tmp), "");
  image(w, kImgBad, 63u, nv::image::encode_image_url("data:image/png;base64,AAAA"), "");
  image(w, kImgTint, 64u, nv::image::encode_image_bytes(red), "");
  w.set(kImgTint, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_TINT, h::rgba(0, 0, 255));
  text_node(w, kHidden, "hidden");
  w.set(kHidden, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
  w.set_bool(kHidden, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_HIDDEN, true);
  // Overlapping siblings: the earlier one has the higher z-index, so it paints on top.
  w.create(kLow);
  size_node(w, kLow, 40.0f, 40.0f);
  w.set(kLow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 0, 255));
  w.set(kLow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 5u);
  w.create(kHigh);
  size_node(w, kHigh, 40.0f, 40.0f);
  w.set(kHigh, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 255));
  w.set(kHigh, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_TOP, h::length_points(-40.0f));
  // Rounded `overflow: hidden` clips its child at the corners.
  w.create(kClip);
  size_node(w, kClip, 40.0f, 40.0f);
  w.set_f32(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 20.0f);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  w.create(kClipChild);
  size_node(w, kClipChild, 40.0f, 40.0f);
  w.set(kClipChild, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(255, 128, 0));
  const uint32_t clip_kids[] = {kClipChild};
  w.set_children(kClip, clip_kids);

  const uint32_t kids[] = {kHeading, kCheck, kDisabled, kSlider, kImgUrl, kImgBytes, kImgFile,
                           kImgBad,  kImgTint, kHidden, kLow,  kHigh,   kClip};
  w.set_children(kColumn, kids);
  w.set(kColumn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);
  const uint32_t root_kids[] = {kColumn};
  w.set_children(1u, root_kids);

  NvQtWidget widget(QtHostConfig{.width = 300.0f, .height = 600.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(widget.viewCount() == 15u);
  widget.show();

  // --- Accessibility through QAccessible.
  const auto iface = [&](uint32_t id) { return QAccessible::queryAccessibleInterface(widget.nativeWidgetForNodeId(id)); };
  QAccessibleInterface* heading = iface(kHeading);
  NV_CHECK(heading->role() == QAccessible::Heading && heading->text(QAccessible::Name) == heading->text(QAccessible::Name));
  NV_CHECK(heading->text(QAccessible::Name).startsWith("Settings"));
  auto* attrs = static_cast<QAccessibleAttributesInterface*>(heading->interface_cast(QAccessible::AttributesInterface));
  NV_CHECK(attrs != nullptr && attrs->attributeValue(QAccessible::Attribute::Level).toInt() == 2);
  QAccessibleInterface* check = iface(kCheck);
  NV_CHECK(check->role() == QAccessible::CheckBox && check->text(QAccessible::Name) == "Agree");
  NV_CHECK(check->text(QAccessible::Description) == "Accept the terms");
  NV_CHECK(check->text(QAccessible::Accelerator) == "Control+Shift+A");
  NV_CHECK(check->state().checkable && check->state().checked && !check->state().disabled);
  QAccessibleActionInterface* act = check->actionInterface();
  NV_CHECK(act != nullptr && act->actionNames() == QStringList{QAccessibleActionInterface::pressAction()});
  NV_CHECK(act->keyBindingsForAction(QAccessibleActionInterface::pressAction()) == QStringList{"Control+Shift+A"});
  NV_CHECK(act->keyBindingsForAction(QStringLiteral("NonExistent")).isEmpty());
  act->doAction(QAccessibleActionInterface::pressAction());
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kCheck) == 1u);  // the accessible press reaches the app
  QAccessibleInterface* disabled = iface(kDisabled);
  NV_CHECK(disabled->state().disabled && disabled->actionInterface()->actionNames().isEmpty());
  NV_CHECK(!widget.nativeWidgetForNodeId(kDisabled)->isEnabled());
  click(widget.nativeWidgetForNodeId(kDisabled), QPointF(2, 2));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kDisabled) == 0u);
  QAccessibleInterface* slider = iface(kSlider);
  NV_CHECK(slider->role() == QAccessible::Slider && slider->valueInterface() != nullptr);
  NV_CHECK(slider->valueInterface()->currentValue().toDouble() == 30.0);
  NV_CHECK(slider->valueInterface()->maximumValue().toDouble() == 100.0);
#if NV_MOD_IMAGE
  NV_CHECK(iface(kImgUrl)->role() == QAccessible::Graphic && iface(kImgUrl)->text(QAccessible::Name) == "Logo");
#endif
  NV_CHECK(widget.accessibilityInfoForNodeId(kHidden)->hidden && iface(kHidden)->state().invisible);
  {
    // CSS `visibility: hidden` keeps the `QWidget` shown so `visibility: visible` descendants can
    // paint, while the hidden node itself paints zero pixels and is excluded from hit testing.
    QWidget* hidden_w = widget.nativeWidgetForNodeId(kHidden);
    NV_CHECK(hidden_w != nullptr);
    const QImage hidden_img = render(hidden_w);
    for (int y = 0; y < hidden_img.height(); ++y) {
      for (int x = 0; x < hidden_img.width(); ++x) NV_CHECK(hidden_img.pixelColor(x, y).alpha() == 0);
    }
    const QPoint center = hidden_w->mapTo(widget.contentRootWidget(), hidden_w->rect().center());
    NV_CHECK(widget.hitTestNode(QPointF(center)) != kHidden);
  }
  NV_CHECK(!widget.accessibilityInfoForNodeId(999u));

  // Semantics changes post accessibility events.
  QAccessible::installUpdateHandler(&record_update);
  QAccessible::installRootObjectHandler(&record_root);
  QAccessible::setActive(true);
  g_events.clear();
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LABEL, "Agreed");
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_KEY_SHORTCUTS, "Alt+A");
  w.set(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_CHECKED, NV_ARIA_TRI_STATE_FALSE);
  flush(host);
  QAccessible::installUpdateHandler(nullptr);
  QAccessible::installRootObjectHandler(nullptr);
  NV_CHECK(std::count(g_events.begin(), g_events.end(), QAccessible::NameChanged) == 1);
  NV_CHECK(std::count(g_events.begin(), g_events.end(), QAccessible::AcceleratorChanged) == 1);
  NV_CHECK(std::count(g_events.begin(), g_events.end(), QAccessible::StateChanged) == 1);
  NV_CHECK(iface(kCheck)->text(QAccessible::Name) == "Agreed" && !iface(kCheck)->state().checked);
  NV_CHECK(iface(kCheck)->text(QAccessible::Accelerator) == "Alt+A");
  NV_CHECK(iface(kCheck)->actionInterface()->keyBindingsForAction(QAccessibleActionInterface::pressAction()) ==
           QStringList{"Alt+A"});
  (void)w.set_str(kCheck, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_KEY_SHORTCUTS, "");
  flush(host);
  NV_CHECK(iface(kCheck)->text(QAccessible::Accelerator).isEmpty());
  NV_CHECK(iface(kCheck)->actionInterface()->keyBindingsForAction(QAccessibleActionInterface::pressAction()).isEmpty());

  // --- Typography: inherited italic / family / underline / color; heading clamps to one line.
  auto* head = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kHeading));
  NV_CHECK(head->text_style().font.italic() && head->text_style().font.underline());
  NV_CHECK(head->text_style().font.family() == "Courier" && head->text_style().color == QColor(200, 0, 0));
  NV_CHECK(head->text_style().max_lines == 1 && head->text_style().align == Qt::AlignHCenter);

  // --- Visuals.
  auto* chk = dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(kCheck));
  NV_CHECK(chk->visual().border_width == 3.0 && chk->visual().border_color == QColor(0, 255, 0));
  NV_CHECK(chk->visual().has_outer_shadow() && chk->visual().has_inset_shadow());
  auto* effect = qobject_cast<QGraphicsOpacityEffect*>(chk->graphicsEffect());
  NV_CHECK(effect != nullptr && approx(effect->opacity(), 0.5, 0.001));
  // The outer shadow is a sibling right below the node, covering offset + spread + blur.
  NvQtShadowWidget* shadow = nullptr;
  for (QObject* o : chk->parentWidget()->children()) {
    if (auto* s = dynamic_cast<NvQtShadowWidget*>(o)) shadow = s;
  }
  NV_CHECK(shadow != nullptr && shadow->testAttribute(Qt::WA_TransparentForMouseEvents));
  NV_CHECK(shadow->geometry().contains(chk->geometry().translated(4, 6).adjusted(-1, -1, 1, 1)));
  {
    const QObjectList& siblings = chk->parentWidget()->children();
    NV_CHECK(siblings.indexOf(shadow) + 1 == siblings.indexOf(chk));
  }
  // Pixels: border ring, inset shadow inside the border, fill in the middle (at half opacity).
  // (Rendered through the parent: a widget's own graphics effect applies when its parent paints it.)
  const QImage col = render(chk->parentWidget());
  const auto at = [&](int x, int y) { return col.pixelColor(chk->geometry().topLeft() + QPoint(x, y)); };
  NV_CHECK(same_rgb(at(30, 1), 0, 255, 0, 10) && at(30, 1).alpha() < 200);  // half-opaque border
  NV_CHECK(at(30, 15).blue() > 100 && at(30, 15).red() < 30);               // fill
  NV_CHECK(at(30, 3).red() > 50);  // yellow inset glow just inside the border
  // Removing the shadows removes the sibling.
  w.set(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 0u);
  w.set_f32(kCheck, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 1.0f);
  flush(host);
  NV_CHECK(chk->graphicsEffect() == nullptr);
  int shadows_left = 0;
  for (QObject* o : chk->parentWidget()->children()) shadows_left += dynamic_cast<NvQtShadowWidget*>(o) ? 1 : 0;
  NV_CHECK(shadows_left == 0);

  // z-index: the earlier, higher-z sibling is stacked above the later one (and promotes into
  // `contentRootWidget()` when `kColumn` is not a stacking context).
  QWidget* low = widget.nativeWidgetForNodeId(kLow);
  QWidget* high = widget.nativeWidgetForNodeId(kHigh);
  const QPoint low_center = low->mapTo(widget.contentRootWidget(), low->rect().center());
  NV_CHECK(low_center == high->mapTo(widget.contentRootWidget(), high->rect().center()));
  const QImage root_img = render(widget.contentRootWidget());
  NV_CHECK(same_rgb(root_img.pixelColor(low_center), 255, 0, 255));
  // Explicit `z-index: 0` on a flex item creates a Step-8 stacking context (paints above `auto`),
  // while clearing `z-index` back to `auto` (`set_none`) returns `kLow` behind later sibling `kHigh`.
  w.set(kLow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 0u);
  flush(host);
  NV_CHECK(same_rgb(render(widget.contentRootWidget()).pixelColor(low_center), 255, 0, 255));
  w.set_none(kLow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX);
  flush(host);
  NV_CHECK(same_rgb(render(widget.contentRootWidget()).pixelColor(low_center), 0, 255, 255));
  // Rounded clip: the child is cut at the corner, intact at the centre.
  const QImage clip_img = render(widget.nativeWidgetForNodeId(kClip));
  NV_CHECK(same_rgb(clip_img.pixelColor(20, 20), 255, 128, 0) && clip_img.pixelColor(1, 1).alpha() == 0);

  // --- Images: decode, fit, tint, cache (`nv::image_qt` PaintComponent plugin).
#if NV_MOD_IMAGE
  const auto img_of = [&](uint32_t id) { return dynamic_cast<NvQtNodeWidget*>(widget.nativeWidgetForNodeId(id)); };
  auto* img_comp = dynamic_cast<const nv::image_qt::QtImagePaintComponent*>(
      host.paint_components().find_paint_by_key(NV_TABLE_IMAGE_KEY));
  NV_CHECK(img_comp != nullptr);
  NV_CHECK(img_comp->resolved_image_for(kImgUrl).width() == 2);
  NV_CHECK(img_comp->entry_for(kImgUrl)->framing.fit == NV_IMAGE_FIT_CONTAIN &&
            img_comp->entry_for(kImgBytes)->framing.fit == NV_IMAGE_FIT_COVER);
  NV_CHECK(img_comp->resolved_image_for(kImgBytes).width() == 4 &&
            img_comp->resolved_image_for(kImgFile).height() == 3);
  NV_CHECK(img_comp->resolved_image_for(kImgBad).isNull());
  NV_CHECK(same_rgb(img_comp->resolved_image_for(kImgTint).pixelColor(1, 1), 0, 0, 255));
  // Contain: 2x2 into 32x16 is centred 16x16; cover fills the box.
  const QImage url_px = render(img_of(kImgUrl));
  NV_CHECK(url_px.pixelColor(2, 8).alpha() == 0 && same_rgb(url_px.pixelColor(16, 8), 0, 255, 0));
  NV_CHECK(same_rgb(render(img_of(kImgBytes)).pixelColor(1, 1), 255, 0, 0));
  // url, red bytes, file, bad (not cached) and the tint (same red bytes: a hit).
  NV_CHECK(img_comp->cache().size() == 3u && img_comp->cache().hits() == 1u && img_comp->cache().misses() == 4u);
  // The same bytes under another resource id hit the cache; unchanged images are not re-resolved.
  w.define_resource(65u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(red));
  w.set(kImgBad, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, 65u);
  flush(host);
  NV_CHECK(img_comp->resolved_image_for(kImgBad).cacheKey() == img_comp->resolved_image_for(kImgBytes).cacheKey());
  NV_CHECK(img_comp->cache().hits() == 2u && img_comp->cache().misses() == 4u);
#endif

  // --- Removal drops the widget.
  w.remove(kImgFile);
  const uint32_t fewer[] = {kHeading, kCheck, kDisabled, kSlider, kImgUrl, kImgBytes, kImgBad, kImgTint,
                            kHidden,  kLow,   kHigh,     kClip};
  w.set_children(kColumn, fewer);
  flush(host);
  NV_CHECK(widget.nativeWidgetForNodeId(kImgFile) == nullptr && widget.viewCount() == 14u);
  widget.hide();
}

/// Local image policy (`host::local_file_path`): a readable local file decodes by path or `file:`
/// URL (percent-encoded too); remote, UNC, and percent-encoded UNC `file:` URLs never reach the
/// filesystem.
void test_url_policy() {
#if NV_MOD_IMAGE
  const nv::host::testing::ScratchDir scratch("nv-qt-url");
  const std::string tmp = scratch.file("a b.png");
  const std::vector<uint8_t> red = png(2, 2, QColor(255, 0, 0));
  {
    std::ofstream out(tmp, std::ios::binary);
    out.write(reinterpret_cast<const char*>(red.data()), static_cast<std::streamsize>(red.size()));
  }
  const auto decodes = [](const std::string& url) {
    return !nv::image_qt::decode_image(nv::image::ImageSource::from_url(url)).isNull();
  };
  std::string encoded = tmp;
  encoded.replace(encoded.find(' '), 1u, "%20");
  NV_CHECK(decodes(tmp) && decodes("file://" + encoded) && decodes("FILE://localhost" + encoded));
  for (const char* url : {"file://host/share/a.png", "file:////host/share/a.png", "file:///%5c%5chost/share/a.png",
                          "file:///%2F%2Fhost/share/a.png", "//host/share/a.png", "\\\\host\\share\\a.png",
                          "https://example.com/a.png", "file:///tmp/%00a.png"}) {
    NV_CHECK(!decodes(url));
  }
  // `asset://` resolves `<exe dir>/assets` under the shared nativeview-assets path policy.
  const std::filesystem::path icons = nv::assets::default_root() / "icons";
  std::filesystem::create_directories(icons);
  std::filesystem::copy_file(tmp, icons / "nv qt asset.png", std::filesystem::copy_options::overwrite_existing);
  NV_CHECK(decodes("asset://icons/nv%20qt%20asset.png") && decodes(" ASSET://icons/nv%20qt%20asset.png"));
  for (const char* url : {"asset://../nv%20qt%20asset.png", "asset://%2e%2e/icons/nv%20qt%20asset.png",
                          "asset:///etc/passwd", "asset://icons", "asset://icons/missing.png",
                          "asset://icons%00/nv%20qt%20asset.png", "asset://icons\\nv%20qt%20asset.png"}) {
    NV_CHECK(!decodes(url));
  }
  std::error_code ec;
  std::filesystem::remove(icons / "nv qt asset.png", ec);
  std::filesystem::remove(icons, ec);
  std::filesystem::remove(icons.parent_path(), ec);
#endif
  NvQtWidget widget(QtHostConfig{.width = 100.0f, .height = 100.0f});
  NV_CHECK(!widget.host().activate(1u, false, 0.0f, 0.0f));
}

void test_a11y_relations_live_modal_keys_and_frame0() {
  constexpr uint32_t kDialog = 2u, kTitle = 3u, kDesc = 4u, kList = 5u, kOpt = 6u, kLive = 7u, kBtn = 8u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kDialog);
  a11y(w, kDialog, NV_ARIA_ROLE_DIALOG, "Confirm");
  w.set_bool(kDialog, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_MODAL, true);
  w.define_resource(90u, h::kAriaRelationsKind,
                    h::encode_aria_relations(h::AriaRelations{"list-1", "title-1", "desc-1", ""}));
  w.set(kDialog, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_RELATIONS, 90u);

  text_node(w, kTitle, "Delete?");
  (void)w.set_str(kTitle, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "title-1");
  text_node(w, kDesc, "Permanent action");
  (void)w.set_str(kDesc, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "desc-1");

  w.create(kList);
  (void)w.set_str(kList, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "list-1");
  a11y(w, kList, NV_ARIA_ROLE_LIST_BOX, "Choices");
  w.set(kList, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ORIENTATION, NV_ARIA_ORIENTATION_VERTICAL);
  w.define_resource(91u, h::kAriaRelationsKind, h::encode_aria_relations(h::AriaRelations{"", "", "", "opt-1"}));
  w.set(kList, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_RELATIONS, 91u);

  text_node(w, kOpt, "Proceed");
  (void)w.set_str(kOpt, NV_TABLE_DEBUG_ID_DESC, NV_TABLE_DEBUG_ID_ID, "opt-1");
  a11y(w, kOpt, NV_ARIA_ROLE_OPTION, "Proceed");

  text_node(w, kLive, "Idle");
  w.set(kLive, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_LIVE, NV_ARIA_LIVE_ASSERTIVE);

  w.create(kBtn);
  size_node(w, kBtn, 40.0f, 24.0f);
  w.set_bool(kBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  subscribe(w, kBtn, {NV_INTERACTION_EVENT_PRESS, NV_INTERACTION_EVENT_KEY_DOWN, NV_INTERACTION_EVENT_KEY_UP});

  const uint32_t list_kids[] = {kOpt};
  w.set_children(kList, list_kids);
  const uint32_t dlg_kids[] = {kTitle, kDesc, kList, kLive, kBtn};
  w.set_children(kDialog, dlg_kids);
  const uint32_t root_kids[] = {kDialog};
  w.set_children(1u, root_kids);

  NvQtWidget widget(QtHostConfig{.width = 320.0f, .height = 240.0f});
  QtHost& host = widget.host();
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();

  const auto iface = [&](uint32_t id) { return QAccessible::queryAccessibleInterface(widget.nativeWidgetForNodeId(id)); };
  QAccessibleInterface* dlg = iface(kDialog);
  NV_CHECK(dlg != nullptr && dlg->state().modal);
  const auto rels = dlg->relations();
  const auto has_rel = [&](QAccessibleInterface* target, QAccessible::RelationFlag flag) {
    for (const auto& [peer, r] : rels) {
      if (peer == target && (r & flag) != 0) return true;
    }
    return false;
  };
  NV_CHECK(has_rel(iface(kTitle), QAccessible::Labelled));
  NV_CHECK(has_rel(iface(kDesc), QAccessible::Described));
  NV_CHECK(has_rel(iface(kList), QAccessible::Controller));
  QAccessibleInterface* list_if = iface(kList);
  NV_CHECK(list_if != nullptr && list_if->focusChild() == iface(kOpt));
  auto* attrs = static_cast<QAccessibleAttributesInterface*>(list_if->interface_cast(QAccessible::AttributesInterface));
  NV_CHECK(attrs != nullptr);
#if QT_VERSION >= QT_VERSION_CHECK(6, 11, 0)
  NV_CHECK(attrs->attributeValue(QAccessible::Attribute::Orientation).value<Qt::Orientation>() == Qt::Vertical);
#endif

  // Live region posts QAccessible::Announcement on text change.
  QAccessible::installUpdateHandler(&record_update);
  QAccessible::installRootObjectHandler(&record_root);
  QAccessible::setActive(true);
  g_events.clear();
  (void)w.set_str(kLive, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Done!");
  flush(host);
  QAccessible::installUpdateHandler(nullptr);
  QAccessible::installRootObjectHandler(nullptr);
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
  NV_CHECK(std::count(g_events.begin(), g_events.end(), QAccessible::Announcement) == 1);
#endif

  // KeyDown / KeyUp dispatch through NvQtNodeWidget with modifiers.
  QWidget* btn = widget.nativeWidgetForNodeId(kBtn);
  QKeyEvent kd(QEvent::KeyPress, Qt::Key_K, Qt::ControlModifier, QStringLiteral("k"));
  QKeyEvent ku(QEvent::KeyRelease, Qt::Key_K, Qt::ControlModifier, QStringLiteral("k"));
  QApplication::sendEvent(btn, &kd);
  QApplication::sendEvent(btn, &ku);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN, kBtn) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_UP, kBtn) == 1u);
  NV_CHECK(app.last(NV_INTERACTION_EVENT_KEY_DOWN)->key() == "k");
  NV_CHECK((app.last(NV_INTERACTION_EVENT_KEY_DOWN)->ev.flags & NV_EVENT_FLAG_MOD_CTRL) != 0u);

  // ABI v6 Frame-0 file save + instant boot (file & bytes) + build_id/corrupt rejection.
  const nv::host::testing::ScratchDir scratch("nv-qt-frame0");
  const std::string f0 = scratch.file("frame0.nv02");
  NV_CHECK(host.save_frame0_file(f0, 42u, 99u));
  std::ifstream in_f0(f0, std::ios::binary);
  const std::vector<uint8_t> f0_bytes((std::istreambuf_iterator<char>(in_f0)), std::istreambuf_iterator<char>());
  NV_CHECK(!f0_bytes.empty());

  NvQtWidget cold_file;
  NV_CHECK(cold_file.host().boot_frame0_file(f0, 42u, 99u));
  NV_CHECK(cold_file.viewCount() == widget.viewCount());
  NV_CHECK(cold_file.accessibilityInfoForNodeId(kDialog)->modal);
  NvQtWidget cold_bytes;
  const uint8_t corrupt[] = {0x4E, 0x56, 0x00, 0xFF};
  NV_CHECK(!cold_bytes.host().boot_frame0_bytes(corrupt, 42u, 99u));
  NV_CHECK(!cold_bytes.host().boot_frame0_bytes(f0_bytes, 41u, 99u));
  NV_CHECK(cold_bytes.host().boot_frame0_bytes(f0_bytes, 42u, 99u));
  NV_CHECK(cold_bytes.viewCount() == widget.viewCount());
  NV_CHECK(cold_bytes.accessibilityInfoForNodeId(kDialog)->modal);
  NvQtWidget mismatch_file;
  NV_CHECK(!mismatch_file.host().boot_frame0_file(f0, 41u, 99u));
  widget.hide();
}

#if NV_MOD_IMAGE
void test_qt_image_sampling_fit_dpr_and_prune() {
  // 2x1 PNG: left pixel pure red, right pixel pure blue.
  auto make_split_png = [](int w, int h) {
    QImage img(w, h, QImage::Format_ARGB32);
    for (int y = 0; y < h; ++y) {
      for (int x = 0; x < w; ++x) {
        img.setPixelColor(x, y, x < w / 2 ? QColor(255, 0, 0) : QColor(0, 0, 255));
      }
    }
    QByteArray out;
    QBuffer buf(&out);
    buf.open(QIODevice::WriteOnly);
    img.save(&buf, "PNG");
    return std::vector<uint8_t>(out.begin(), out.end());
  };

  constexpr uint32_t kCol = 2u, kNearest = 3u, kLinear = 4u, kFill = 5u, kNone = 6u,
                     kScaleSmall = 7u, kScaleLarge = 8u;
  const auto split2x1 = make_split_png(2, 1);
  const auto green4x2 = png(4, 2, QColor(0, 255, 0));
  const auto green40x20 = png(40, 20, QColor(0, 255, 0));

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCol);
  w.set(kCol, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);

  auto add_img = [&](uint32_t id, uint32_t res, const std::vector<uint8_t>& bytes, float bw,
                     float bh, uint32_t fit, uint32_t sampling) {
    w.create(id);
    w.define_resource(res, nv::image::kImageSrcKind, nv::image::encode_image_bytes(bytes));
    w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, res);
    w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, fit);
    w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SAMPLING, sampling);
    size_node(w, id, bw, bh);
  };

  add_img(kNearest, 100u, split2x1, 20.0f, 10.0f, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  add_img(kLinear, 101u, split2x1, 20.0f, 10.0f, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_LINEAR);
  add_img(kFill, 102u, green4x2, 20.0f, 20.0f, NV_IMAGE_FIT_FILL, NV_IMAGE_SAMPLING_NEAREST);
  add_img(kNone, 103u, green4x2, 20.0f, 20.0f, NV_IMAGE_FIT_NONE, NV_IMAGE_SAMPLING_NEAREST);
  add_img(kScaleSmall, 104u, green4x2, 20.0f, 20.0f, NV_IMAGE_FIT_SCALE_DOWN,
          NV_IMAGE_SAMPLING_NEAREST);
  add_img(kScaleLarge, 105u, green40x20, 20.0f, 20.0f, NV_IMAGE_FIT_SCALE_DOWN,
          NV_IMAGE_SAMPLING_NEAREST);

  const uint32_t kids[] = {kNearest, kLinear, kFill, kNone, kScaleSmall, kScaleLarge};
  w.set_children(kCol, kids);
  const uint32_t root_kids[] = {kCol};
  w.set_children(1u, root_kids);

  NvQtWidget widget(QtHostConfig{.width = 200.0f, .height = 200.0f});
  QtHost& host = widget.host();
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  widget.show();

  // NEAREST keeps crisp red/blue seam at x=9/x=10; LINEAR blends across the center seam.
  const QImage near_px = render(widget.nativeWidgetForNodeId(kNearest));
  const QImage lin_px = render(widget.nativeWidgetForNodeId(kLinear));
  NV_CHECK(same_rgb(near_px.pixelColor(9, 5), 255, 0, 0) &&
            same_rgb(near_px.pixelColor(10, 5), 0, 0, 255));
  const QColor blend_l = lin_px.pixelColor(9, 5);
  const QColor blend_r = lin_px.pixelColor(10, 5);
  NV_CHECK((blend_l.red() > 20 && blend_l.blue() > 20) ||
            (blend_r.red() > 20 && blend_r.blue() > 20));

  // FILL covers the entire 20x20 box; NONE centers 4x2 inside 20x20 (corners transparent).
  const QImage fill_px = render(widget.nativeWidgetForNodeId(kFill));
  NV_CHECK(same_rgb(fill_px.pixelColor(1, 1), 0, 255, 0) &&
            same_rgb(fill_px.pixelColor(18, 18), 0, 255, 0));
  const QImage none_px = render(widget.nativeWidgetForNodeId(kNone));
  NV_CHECK(none_px.pixelColor(1, 1).alpha() == 0 &&
            same_rgb(none_px.pixelColor(10, 10), 0, 255, 0));

  // SCALE_DOWN: smaller than box behaves like NONE; larger than box behaves like CONTAIN (20x10).
  const QImage sd_small = render(widget.nativeWidgetForNodeId(kScaleSmall));
  NV_CHECK(sd_small.pixelColor(1, 1).alpha() == 0 && sd_small.pixelColor(4, 10).alpha() == 0 &&
            same_rgb(sd_small.pixelColor(10, 10), 0, 255, 0));
  const QImage sd_large = render(widget.nativeWidgetForNodeId(kScaleLarge));
  NV_CHECK(sd_large.pixelColor(10, 1).alpha() == 0 &&
            same_rgb(sd_large.pixelColor(1, 10), 0, 255, 0) &&
            same_rgb(sd_large.pixelColor(18, 10), 0, 255, 0));

  // Odd-size fractional DPR (`3x3 @ 2x`, `1x1 @ 2x`): `image_fit_rects` keeps `src` strictly in
  // bounds without rounding overflow, rejects non-finite / > UINT32_MAX sizes, and `paint_image`
  // renders cleanly across all fit modes.
  for (const uint8_t fit : {NV_IMAGE_FIT_COVER, NV_IMAGE_FIT_CONTAIN, NV_IMAGE_FIT_FILL,
                            NV_IMAGE_FIT_NONE, NV_IMAGE_FIT_SCALE_DOWN}) {
    QRectF dst, src;
    NV_CHECK(nv::image_qt::image_fit_rects(fit, QRectF(0, 0, 10, 10), QSizeF(1.5, 1.5), dst, src));
    NV_CHECK(src.left() >= 0.0 && src.top() >= 0.0 && src.right() <= 1.5001 &&
              src.bottom() <= 1.5001);
    NV_CHECK(nv::image_qt::image_fit_rects(fit, QRectF(0, 0, 1, 1), QSizeF(1.5, 1.5), dst, src));
    NV_CHECK(src.left() >= 0.0 && src.top() >= 0.0 && src.right() <= 1.5001 &&
              src.bottom() <= 1.5001);
    QImage odd3(3, 3, QImage::Format_RGBA8888_Premultiplied);
    odd3.fill(QColor(255, 0, 0));
    odd3.setDevicePixelRatio(2.0);
    QImage canvas(10, 10, QImage::Format_ARGB32_Premultiplied);
    canvas.fill(Qt::transparent);
    QPainter painter(&canvas);
    NV_CHECK(nv::image_qt::paint_image(painter, QRectF(0, 0, 10, 10), odd3, fit,
                                         NV_IMAGE_SAMPLING_NEAREST));
    painter.end();
    NV_CHECK(same_rgb(canvas.pixelColor(5, 5), 255, 0, 0));

    QImage odd1(1, 1, QImage::Format_RGBA8888_Premultiplied);
    odd1.fill(QColor(0, 0, 255));
    odd1.setDevicePixelRatio(2.0);
    canvas.fill(Qt::transparent);
    QPainter p1(&canvas);
    NV_CHECK(nv::image_qt::paint_image(p1, QRectF(0, 0, 10, 10), odd1, fit,
                                         NV_IMAGE_SAMPLING_NEAREST));
    p1.end();
    NV_CHECK(same_rgb(canvas.pixelColor(5, 5), 0, 0, 255));
  }
  {
    QRectF dst, src;
    NV_CHECK(!nv::image_qt::image_fit_rects(
        NV_IMAGE_FIT_COVER, QRectF(0, 0, 10, 10),
        QSizeF(std::numeric_limits<double>::quiet_NaN(), 10.0), dst, src));
    NV_CHECK(!nv::image_qt::image_fit_rects(
        NV_IMAGE_FIT_COVER, QRectF(0, 0, 10, 10), QSizeF(1.0e20, 10.0), dst, src));
  }

  // `prune_resources()` clears cache & resolved images; next paint re-decodes cleanly.
  auto* img_comp = dynamic_cast<const nv::image_qt::QtImagePaintComponent*>(
      host.paint_components().find_paint_by_key(NV_TABLE_IMAGE_KEY));
  NV_CHECK(img_comp != nullptr && img_comp->cache().size() > 0u);
  host.prune_paint_resources();
  NV_CHECK(img_comp->cache().size() == 0u && img_comp->resolved_image_for(kFill).isNull());
  const QImage resumed = render(widget.nativeWidgetForNodeId(kFill));
  NV_CHECK(same_rgb(resumed.pixelColor(10, 10), 0, 255, 0) && img_comp->cache().size() == 1u);
  widget.hide();
}
#endif

void test_list_item_set_position_and_custom_attributes() {
  constexpr uint32_t kList = 2u, kA = 3u, kB = 4u, kC = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kList);
  a11y(w, kList, NV_ARIA_ROLE_LIST, "Steps");
  for (auto [id, lbl] : std::array<std::pair<uint32_t, const char*>, 3>{{{kA, "One"}, {kB, "Two"}, {kC, "Three"}}}) {
    w.create(id);
    a11y(w, id, NV_ARIA_ROLE_LIST_ITEM, lbl);
    size_node(w, id, 100.0f, 20.0f);
  }
  w.set(kB, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_NONE);
  const uint32_t kids[] = {kA, kB, kC};
  const uint32_t roots[] = {kList};
  w.set_children(kList, kids);
  w.set_children(1u, roots);

  NvQtWidget widget;
  NV_CHECK(widget.host().attach_interface(&ScriptedApp::get_interface));
  auto check_pos = [&](uint32_t id, const char* pos, const char* size) {
    QWidget* qw = widget.nativeWidgetForNodeId(id);
    NV_CHECK(qw != nullptr);
    QAccessibleInterface* iface = QAccessible::queryAccessibleInterface(qw);
    NV_CHECK(iface != nullptr && iface->role() == QAccessible::ListItem);
    auto* attrs = iface->attributesInterface();
    NV_CHECK(attrs != nullptr && attrs->attributeKeys().contains(QAccessible::Attribute::Custom));
    const auto map = attrs->attributeValue(QAccessible::Attribute::Custom).value<QHash<QString, QString>>();
    NV_CHECK(map.value(QStringLiteral("posinset")) == QLatin1String(pos));
    NV_CHECK(map.value(QStringLiteral("setsize")) == QLatin1String(size));
  };
  check_pos(kA, "1", "2");
  check_pos(kC, "2", "2");

  w.set(kB, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
  flush(widget.host());
  check_pos(kA, "1", "3");
  check_pos(kB, "2", "3");
  check_pos(kC, "3", "3");
}

}  // namespace

void nv_test_qt_list_a11y() {
  test_list_item_set_position_and_custom_attributes();
}

void nv_test_qt_a11y_and_media() {
  test_list_item_set_position_and_custom_attributes();
  test_a11y_images_and_visuals();
  test_url_policy();
  test_a11y_relations_live_modal_keys_and_frame0();
#if NV_MOD_IMAGE
  test_qt_image_sampling_fit_dpr_and_prune();
#endif
}
