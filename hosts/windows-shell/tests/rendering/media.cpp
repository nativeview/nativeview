// Windows host model (portable): inherited typography, text inputs (controlled echo, submit,
// focus, secure / multiline), images (URL, inline bytes, invalid, fit placement), box shadows,
// visibility, z-order, hit testing, presses (down/up targets, disabled ancestors), cursors,
// hover, links (openable schemes only), and damage rects.
#include "nv_host_modules.generated.h"
#include "../helpers.hpp"

#include <nv/host/core_resources.hpp>
#include <nv/image/source.hpp>
#include <nv/media_fit/placement.hpp>

#include <algorithm>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace h = nv::host;

constexpr uint32_t kColumn = 2u, kHeading = 3u, kEntry = 4u, kSecret = 5u, kNotes = 6u, kImgUrl = 7u, kImgBytes = 8u,
                   kImgBad = 9u, kHidden = 10u, kShown = 11u, kLink = 12u, kLinkText = 13u, kGrab = 14u, kHover = 15u,
                   kCard = 16u, kBelow = 17u, kAbove = 18u, kDisabled = 19u, kBadLink = 20u, kInsideDisabled = 21u;

void image(h::Nv02Writer& w, uint32_t id, uint32_t res, std::span<const uint8_t> src, uint32_t fit) {
  w.create(id);
  w.define_resource(res, nv::image::kImageSrcKind, src);
  w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_SRC, res);
  w.set(id, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_FIT, fit);
  sized(w, id, 32.0f, 16.0f);
}

void input(h::Nv02Writer& w, uint32_t id, std::string_view value) {
  w.create(id);
  (void)w.set_str(id, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, value);
  events(w, id, {NV_TEXT_INPUT_EVENT_CHANGE, NV_TEXT_INPUT_EVENT_SUBMIT});
  events(w, id, {NV_INTERACTION_EVENT_FOCUS, NV_INTERACTION_EVENT_BLUR});
  sized(w, id, 160.0f, 24.0f);
}

void absolute(h::Nv02Writer& w, uint32_t id, float left, float top, float width, float height, int32_t z) {
  w.create(id);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(left));
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(top));
  sized(w, id, width, height);
  w.set(id, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(z));
}

void test_pure_helpers() {
  // Image placement for every `NV_IMAGE_FIT_*` via shared `nv::media_fit::compute_placement`
  // (100x50 box, 20x20 image).
  const auto place_box = [](uint32_t fit, const Rect& r, uint32_t iw, uint32_t ih) {
    return nv::media_fit::compute_placement(r.x, r.y, r.width, r.height, static_cast<float>(iw),
                                            static_cast<float>(ih), fit);
  };
  const auto dst_of = [](const nv::media_fit::ImagePlacement& p) { return Rect{p.dst_x, p.dst_y, p.dst_w, p.dst_h}; };
  const auto src_of = [](const nv::media_fit::ImagePlacement& p) { return Rect{p.src_x, p.src_y, p.src_w, p.src_h}; };
  const Rect box{10.0f, 10.0f, 100.0f, 50.0f};
  const auto fill = place_box(NV_IMAGE_FIT_FILL, box, 20u, 20u);
  NV_CHECK(fill && dst_of(*fill) == box && (src_of(*fill) == Rect{0.0f, 0.0f, 20.0f, 20.0f}));
  const auto contain = place_box(NV_IMAGE_FIT_CONTAIN, box, 20u, 20u);
  NV_CHECK(contain && (dst_of(*contain) == Rect{35.0f, 10.0f, 50.0f, 50.0f}));
  const auto cover = place_box(NV_IMAGE_FIT_COVER, box, 20u, 20u);
  NV_CHECK(cover && dst_of(*cover) == box && (src_of(*cover) == Rect{0.0f, 5.0f, 20.0f, 10.0f}));
  const auto none = place_box(NV_IMAGE_FIT_NONE, box, 20u, 20u);
  NV_CHECK(none && (dst_of(*none) == Rect{50.0f, 25.0f, 20.0f, 20.0f}) && (src_of(*none) == Rect{0.0f, 0.0f, 20.0f, 20.0f}));
  const auto down_small = place_box(NV_IMAGE_FIT_SCALE_DOWN, box, 20u, 20u);
  NV_CHECK(down_small && dst_of(*down_small) == dst_of(*none));
  const auto down_big = place_box(NV_IMAGE_FIT_SCALE_DOWN, box, 400u, 400u);
  NV_CHECK(down_big && (dst_of(*down_big) == Rect{35.0f, 10.0f, 50.0f, 50.0f}));
  const auto none_big = place_box(NV_IMAGE_FIT_NONE, box, 400u, 400u);  // centred crop
  NV_CHECK(none_big && dst_of(*none_big) == box && (src_of(*none_big) == Rect{150.0f, 175.0f, 100.0f, 50.0f}));
  NV_CHECK(!place_box(NV_IMAGE_FIT_COVER, Rect{}, 20u, 20u));
  NV_CHECK(!place_box(NV_IMAGE_FIT_COVER, box, 0u, 20u) &&
            !nv::media_fit::compute_placement(10.0f, 10.0f, NAN, 50.0f, 20.0f, 20.0f, NV_IMAGE_FIT_COVER));

  // Shadow damage reach: offset + spread + 3 sigma of blur (sigma = blur / 2), outer and painting
  // shadows only (inset and clear ones never reach beyond the box).
  const h::BoxShadow hard{2.0f, 3.0f, 0.0f, 1.0f, h::rgba(0, 0, 0, 128), false};
  const h::BoxShadow soft{0.0f, 4.0f, 8.0f, 0.0f, h::rgba(0, 0, 0, 255), false};
  NV_CHECK(approx(shadow_reach(std::span(&hard, 1u)), 4.0, 1e-6) && approx(shadow_reach(std::span(&soft, 1u)), 16.0, 1e-6));
  const h::BoxShadow quiet[] = {{0, 0, 40, 0, h::rgba(0, 0, 0), true}, {0, 0, 40, 9, h::rgba(0, 0, 0, 0), false}, soft};
  NV_CHECK(approx(shadow_reach(quiet), 16.0, 1e-6) && shadow_reach({}) == 0.0f);
}

void test_scene_inputs_and_pointer() {
  const std::vector<uint8_t> png_bytes = {0x89, 'P', 'N', 'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3};
  const std::vector<uint8_t> url = nv::image::encode_image_url("data:image/png;base64,iVBORw0KGgo=");
  const std::vector<uint8_t> bytes = nv::image::encode_image_bytes(png_bytes);
  const std::vector<uint8_t> empty_url = nv::image::encode_image_url("");  // decodes, but names nothing
  const h::BoxShadow shadows[] = {{0.0f, 2.0f, 6.0f, 0.0f, h::rgba(0, 0, 0, 64), false},
                                  {0.0f, 0.0f, 0.0f, 1.0f, h::rgba(255, 0, 0), true}};

  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kColumn);
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_STYLE, NV_FONT_STYLE_ITALIC);
  (void)w.set_text_res(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_FAMILY, 901u, "Inter");
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_TEXT_DECORATION, NV_TEXT_DECORATION_UNDERLINE);
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_COLOR, h::rgba(10, 20, 30));
  w.set(kColumn, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);

  text_node(w, kHeading, "Settings");
  input(w, kEntry, "hi");
  (void)w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Name");
  w.set(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 8u);
  input(w, kSecret, "");
  w.set(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_INPUT_KIND, NV_INPUT_KIND_PASSWORD);
  w.set_bool(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);  // secure wins
  input(w, kNotes, "line");
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY, true);
  image(w, kImgUrl, 40u, url, NV_IMAGE_FIT_CONTAIN);
  (void)w.set_str(kImgUrl, NV_TABLE_IMAGE_DESC, NV_TABLE_IMAGE_ALT, "Logo");
  image(w, kImgBytes, 41u, bytes, NV_IMAGE_FIT_COVER);
  image(w, kImgBad, 42u, empty_url, NV_IMAGE_FIT_COVER);
  w.create(kHidden);  // hidden parent, explicitly visible child
  sized(w, kHidden, 40.0f, 10.0f);
  w.set(kHidden, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
  text_node(w, kShown, "shown");
  w.set(kShown, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_VISIBLE);
  const uint32_t hidden_kids[] = {kShown};
  w.set_children(kHidden, hidden_kids);
  w.create(kLink);
  w.set(kLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  w.set(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_POINTER);
  w.set_bool(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  events(w, kLink, {NV_INTERACTION_EVENT_PRESS});
  sized(w, kLink, 80.0f, 20.0f);
  text_node(w, kLinkText, "Docs");
  const uint32_t link_kids[] = {kLinkText};
  w.set_children(kLink, link_kids);
  w.create(kGrab);
  sized(w, kGrab, 50.0f, 20.0f);
  w.set(kGrab, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_GRAB);
  w.create(kHover);
  sized(w, kHover, 50.0f, 20.0f);
  events(w, kHover,
         {NV_INTERACTION_EVENT_POINTER_ENTER, NV_INTERACTION_EVENT_POINTER_LEAVE, NV_INTERACTION_EVENT_POINTER_MOVE});
  w.create(kCard);
  sized(w, kCard, 60.0f, 30.0f);
  w.define_resource(43u, h::kBoxShadowsKind, h::encode_box_shadows(shadows));
  w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BOX_SHADOWS, 43u);
  w.set_f32(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_RADIUS, 6.0f);
  w.set_f32(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
  w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_COLOR, h::rgba(1, 2, 3));
  w.set_f32(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f);
  w.create(kDisabled);  // disabled, with a pressable child: the child takes no presses either
  sized(w, kDisabled, 50.0f, 20.0f);
  events(w, kDisabled, {NV_INTERACTION_EVENT_PRESS});
  w.set_bool(kDisabled, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  w.create(kInsideDisabled);
  sized(w, kInsideDisabled, 20.0f, 10.0f);
  events(w, kInsideDisabled, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t disabled_kids[] = {kInsideDisabled};
  w.set_children(kDisabled, disabled_kids);
  w.create(kBadLink);  // inert node without press subscription
  sized(w, kBadLink, 80.0f, 20.0f);
  const uint32_t column_kids[] = {kHeading, kEntry, kSecret, kNotes, kImgUrl, kImgBytes, kImgBad,
                                  kHidden, kLink, kGrab, kHover, kCard, kDisabled, kBadLink};
  w.set_children(kColumn, column_kids);
  // Overlapping absolute siblings: the earlier one has the higher z-index, so it paints on top.
  absolute(w, kAbove, 300.0f, 10.0f, 50.0f, 50.0f, 5);
  events(w, kAbove, {NV_INTERACTION_EVENT_PRESS});
  absolute(w, kBelow, 320.0f, 20.0f, 50.0f, 50.0f, 0);
  events(w, kBelow, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t root_kids[] = {kColumn, kAbove, kBelow};
  w.set_children(1u, root_kids);
  // Controlled input: the app upper-cases what it receives.
  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE) || e.ev.node != kEntry) return;
    std::string upper = e.text;
    for (char& c : upper) c = static_cast<char>(c >= 'a' && c <= 'z' ? c - 32 : c);
    (void)a.w.set_str(kEntry, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, upper);
  };

  const auto host_owner = make_host(WinHostConfig{.width = 480.0f, .height = 900.0f});
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const NvWinVisualTree& tree = host.visual_tree();

  // Kinds and interaction.
  NV_CHECK(node(host, kHeading).kind == h::NodeKind::Text && node(host, kHeading).text == "Settings");
  NV_CHECK(node(host, kLink).kind == h::NodeKind::View && node(host, kImgUrl).kind == h::NodeKind::View);
  NV_CHECK(node(host, kDisabled).interaction.disabled && !node(host, kDisabled).wants(NV_INTERACTION_EVENT_PRESS));

  // Inherited typography reaches every text-bearing descendant; explicit values win.
  for (const uint32_t id : {kHeading, kLinkText, kEntry}) {
    const TextPaint& t = node(host, id).text_style;
    NV_CHECK(t.font_style == NV_FONT_STYLE_ITALIC && t.font_family == "Inter" && t.font_weight == 700u);
    NV_CHECK(t.text_decoration == NV_TEXT_DECORATION_UNDERLINE && t.color == h::rgba(10, 20, 30));
  }

  // Text inputs (`nv::text_input_windows` NativeViewComponent plugin): snapshots & dispatch.
#if NV_MOD_TEXT_INPUT
  NV_CHECK(nv::text_input_windows::text_input_count(tree) == 3u);
  const auto entry_snap = nv::text_input_windows::text_input_snapshot(tree, kEntry);
  const auto secret_snap = nv::text_input_windows::text_input_snapshot(tree, kSecret);
  const auto notes_snap = nv::text_input_windows::text_input_snapshot(tree, kNotes);
  NV_CHECK(entry_snap && entry_snap->value == "hi" && entry_snap->placeholder == "Name" &&
            entry_snap->max_length == 8u && !entry_snap->effective_secure());
  NV_CHECK(secret_snap && secret_snap->effective_secure() && !secret_snap->effective_multiline());  // secure: single-line
  NV_CHECK(notes_snap && notes_snap->effective_multiline() && notes_snap->read_only);
  NV_CHECK(host.dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, kEntry, NV_TEXT_INPUT_EVENT_CHANGE, "hey"));
  const auto entry_after = nv::text_input_windows::text_input_snapshot(tree, kEntry);
  NV_CHECK(app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "hey" && entry_after && entry_after->value == "HEY");
  NV_CHECK(!host.dispatch_table_event_text(NV_TABLE_TEXT_INPUT_KEY, kEntry, NV_TEXT_INPUT_EVENT_SUBMIT, "HEY") &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT)->text == "HEY");
  (void)host.dispatch_focus(kEntry, true);
  (void)host.dispatch_focus(kEntry, false);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_FOCUS, kEntry) == 1u &&
            app.count(NV_INTERACTION_EVENT_BLUR, kEntry) == 1u);
#endif

  // Images (`nv::image_windows` PaintComponent): URL, inline bytes (content-hash key), empty source.
#if NV_MOD_IMAGE
  auto* img_comp = dynamic_cast<const nv::image_windows::WinImagePaintComponent*>(
      tree.components().find_paint_by_key(NV_TABLE_IMAGE_KEY));
  NV_CHECK(img_comp != nullptr);
  const auto* e_url = img_comp->entry_for(kImgUrl);
  const auto* e_bytes = img_comp->entry_for(kImgBytes);
  const auto* e_bad = img_comp->entry_for(kImgBad);
  NV_CHECK(e_url != nullptr && e_url->url == "data:image/png;base64,iVBORw0KGgo=" &&
            e_url->cache_key.empty() && e_url->cache_key_view() == e_url->url &&
            e_url->framing.fit == NV_IMAGE_FIT_CONTAIN);
  NV_CHECK(e_bytes != nullptr && e_bytes->encoded == png_bytes &&
            e_bytes->cache_key_view().starts_with("bytes:"));
  NV_CHECK(e_bad != nullptr && e_bad->empty());
#endif
  {
    const auto empty_bytes_wire = nv::image::encode_image_bytes({});
    const auto decoded = nv::image::decode_image_src(empty_bytes_wire);
    NV_CHECK(decoded.has_value() && decoded->is_encoded_bytes() && decoded->encoded.empty());
  }

  // Box shadows decoded, visual style.
  const WinNodeVisual& card = node(host, kCard);
  NV_CHECK(card.shadows.size() == 2u && card.shadows[0] == shadows[0] && card.shadows[1].inset);
  NV_CHECK(card.visual.border_width == 2.0f && card.visual.border_color == h::rgba(1, 2, 3));
  NV_CHECK(approx(tree.frame_of(kCard)->opacity, 0.5, 1e-6));

  // Visibility: a hidden parent is not painted / hit, its visible child is.
  NV_CHECK(!tree.frame_of(kHidden)->visible && tree.frame_of(kShown)->visible);
  const auto [hx, hy] = center(host, kHidden);
  const WinNodeVisual* shown_hit = tree.hit_test(hx, hy);
  NV_CHECK(shown_hit == nullptr || shown_hit->id != kHidden);

  // Z-order: paint order follows z-index; the topmost overlapping node takes the press.
  const std::vector<uint32_t> order = paint_order(host);
  const auto pos = [&order](uint32_t id) { return std::find(order.begin(), order.end(), id) - order.begin(); };
  NV_CHECK(pos(kBelow) < pos(kAbove) && pos(kColumn) < pos(kBelow));
  (void)click(host, 330.0f, 30.0f);
  (void)click(host, 360.0f, 65.0f);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kAbove) == 1u &&
            app.count(NV_INTERACTION_EVENT_PRESS, kBelow) == 1u);
  const auto* press = app.last(NV_INTERACTION_EVENT_PRESS);
  NV_CHECK(approx(h::event_payload_f32(press->ev, 0u), 360.0, 0.5) &&
            approx(h::event_payload_f32(press->ev, 1u), 65.0, 0.5));  // surface coordinates (W3C click)

  // A press needs its release on the press chain: dragging off cancels it (core tracker).
  const size_t above_presses = app.count(NV_INTERACTION_EVENT_PRESS, kAbove);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 330.0f, 30.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_MOVE, 5.0f, 5.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 5.0f, 5.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kAbove) == above_presses);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 330.0f, 30.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 335.0f, 35.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kAbove) == above_presses + 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 330.0f, 30.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kAbove) == above_presses + 1u);  // no matching down

  // Disabled nodes, and everything inside them, take no press.
  const auto [dx, dy] = center(host, kDisabled);
  (void)click(host, dx, dy);
  const auto [ix, iy] = center(host, kInsideDisabled);
  (void)click(host, ix, iy);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kDisabled) == 0u &&
            app.count(NV_INTERACTION_EVENT_PRESS, kInsideDisabled) == 0u);
  // Pressable link dispatches Press; inert node takes no press.
  const auto [lx, ly] = center(host, kLinkText);
  (void)click(host, lx, ly);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kLink) == 1u);
  const auto [bx, by] = center(host, kBadLink);
  const size_t presses = app.count(NV_INTERACTION_EVENT_PRESS);
  (void)click(host, bx, by);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS) == presses);
  NV_CHECK(host.cursor_at(bx, by) == NV_CURSOR_KIND_AUTO);

  // Cursors: explicit kind, POINTER over links, AUTO elsewhere.
  const auto [gx, gy] = center(host, kGrab);
  NV_CHECK(host.cursor_at(gx, gy) == NV_CURSOR_KIND_GRAB);
  NV_CHECK(host.cursor_at(lx, ly) == NV_CURSOR_KIND_POINTER);
  NV_CHECK(host.cursor_at(470.0f, 890.0f) == NV_CURSOR_KIND_AUTO);

  // Hover: enter once, move while inside, leave on exit / window leave.
  const auto [vx, vy] = center(host, kHover);
  const auto move = [&host](float x, float y) {
    (void)host.pointer(NV_INTERACTION_EVENT_POINTER_MOVE, x, y, 1u, NV_POINTER_TYPE_MOUSE);
  };
  move(vx, vy);
  move(vx + 1.0f, vy);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kHover) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kHover) == 2u &&
            approx(h::event_payload_f32(app.last(NV_INTERACTION_EVENT_POINTER_MOVE)->ev, 0u), vx + 1.0f, 0.5));
  move(gx, gy);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 1u);
  move(vx, vy);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_LEAVE, vx, vy, 1u, NV_POINTER_TYPE_MOUSE);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kHover) == 2u &&
            app.count(NV_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 2u);

  // Geometry-only change (`move`): padding on the column shifts every child; positions follow.
  const float heading_y = abs_rect(host, kHeading).y;
  const WinNodeVisual* heading_view = tree.find(kHeading);
  w.set(kColumn, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(30.0f));
  flush(host);
  NV_CHECK(approx(abs_rect(host, kHeading).y, heading_y + 30.0f, 0.5) && tree.find(kHeading) == heading_view);
  // A resource republished under the same id (new bytes) is re-read; an unrelated update is not.
  const std::vector<uint8_t> png2 = {0x89, 'P', 'N', 'G', 0x0D, 0x0A, 0x1A, 0x0A, 7, 7};
  w.define_resource(41u, nv::image::kImageSrcKind, nv::image::encode_image_bytes(png2));
  flush(host);
#if NV_MOD_IMAGE
  NV_CHECK(img_comp->entry_for(kImgBytes) != nullptr && img_comp->entry_for(kImgBytes)->encoded == png2);
#endif

  // Damage: an idle frame or a hover with no app change repaints nothing; a change repaints the
  // view's old and new bounds (shadows included), not the surface.
  (void)host.take_damage();
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_MOVE, 5.0f, 5.0f, 1u, NV_POINTER_TYPE_MOUSE);
  (void)host.pump();
  NV_CHECK(host.take_damage().empty());
  const Rect card_rect = abs_rect(host, kCard);
  w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(9, 9, 9));
  flush(host);
  const Rect damage = host.take_damage();
  NV_CHECK(damage.x <= card_rect.x - 1.0f && damage.right() >= card_rect.right() + 1.0f);  // shadow reach
  NV_CHECK(damage.width < 200.0f && damage.height < 100.0f);

  // Removal drops the view and its text-input registration.
  w.remove(kSecret);
  const uint32_t fewer[] = {kHeading, kEntry,  kNotes, kImgUrl, kImgBytes, kImgBad, kHidden,
                            kLink,    kGrab,   kHover, kCard,   kDisabled, kBadLink};
  w.set_children(kColumn, fewer);
  flush(host);
  NV_CHECK(tree.find(kSecret) == nullptr);
#if NV_MOD_TEXT_INPUT
  NV_CHECK(nv::text_input_windows::text_input_count(tree) == 2u);
#endif
  // A kind change (view -> text input) recreates the view.
  (void)w.set_str(kGrab, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "now an input");
  flush(host);
#if NV_MOD_TEXT_INPUT
  NV_CHECK(nv::text_input_windows::text_input_count(tree) == 3u);
  const auto grab_snap = nv::text_input_windows::text_input_snapshot(tree, kGrab);
  NV_CHECK(grab_snap && grab_snap->value == "now an input");
#endif
}

}  // namespace

void nv_test_win_media_and_input() {
  test_pure_helpers();
  test_scene_inputs_and_pointer();
}
