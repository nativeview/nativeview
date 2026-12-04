// Windows host model (portable): inherited typography, text inputs (controlled echo, submit,
// focus, secure / multiline), images (URL, inline bytes, invalid, fit placement), box shadows,
// visibility, z-order, hit testing, presses (down/up targets, disabled ancestors), cursors,
// hover, links (openable schemes only), and damage rects.
#include "nve_host_modules.generated.h"
#include "windows_test_helpers.hpp"

#include <nve/host/core_resources.hpp>
#include <nve/image/image_source.hpp>
#include <nve/media_fit/placement.hpp>

#include <algorithm>
#include <vector>

namespace {

using namespace nve::win;
using namespace nve::win::test;
namespace h = nve::host;

constexpr uint32_t kColumn = 2u, kHeading = 3u, kEntry = 4u, kSecret = 5u, kNotes = 6u, kImgUrl = 7u, kImgBytes = 8u,
                   kImgBad = 9u, kHidden = 10u, kShown = 11u, kLink = 12u, kLinkText = 13u, kGrab = 14u, kHover = 15u,
                   kCard = 16u, kBelow = 17u, kAbove = 18u, kDisabled = 19u, kBadLink = 20u, kInsideDisabled = 21u;

void image(h::Nve2Writer& w, uint32_t id, uint32_t res, std::span<const uint8_t> src, uint32_t fit) {
  w.create(id);
  w.define_resource(res, nve::image::kImageSrcKind, src);
  w.set(id, NVE_TABLE_IMAGE_DESC, NVE_TABLE_IMAGE_SRC, res);
  w.set(id, NVE_TABLE_IMAGE_DESC, NVE_TABLE_IMAGE_FIT, fit);
  sized(w, id, 32.0f, 16.0f);
}

void input(h::Nve2Writer& w, uint32_t id, std::string_view value) {
  w.create(id);
  (void)w.set_str(id, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, value);
  events(w, id, {NVE_TEXT_INPUT_EVENT_CHANGE, NVE_TEXT_INPUT_EVENT_SUBMIT});
  events(w, id, {NVE_INTERACTION_EVENT_FOCUS, NVE_INTERACTION_EVENT_BLUR});
  sized(w, id, 160.0f, 24.0f);
}

void absolute(h::Nve2Writer& w, uint32_t id, float left, float top, float width, float height, int32_t z) {
  w.create(id);
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_POSITION, NVE_POSITION_ABSOLUTE);
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_INSET_LEFT, h::length_points(left));
  w.set(id, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_INSET_TOP, h::length_points(top));
  sized(w, id, width, height);
  w.set(id, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(z));
}

void test_pure_helpers() {
  // Image placement for every `NVE_IMAGE_FIT_*` via shared `nve::media_fit::compute_placement`
  // (100x50 box, 20x20 image).
  const auto place_box = [](uint32_t fit, const Rect& r, uint32_t iw, uint32_t ih) {
    return nve::media_fit::compute_placement(r.x, r.y, r.width, r.height, iw, ih, fit);
  };
  const auto dst_of = [](const nve::media_fit::ImagePlacement& p) { return Rect{p.dst_x, p.dst_y, p.dst_w, p.dst_h}; };
  const auto src_of = [](const nve::media_fit::ImagePlacement& p) { return Rect{p.src_x, p.src_y, p.src_w, p.src_h}; };
  const Rect box{10.0f, 10.0f, 100.0f, 50.0f};
  const auto fill = place_box(NVE_IMAGE_FIT_FILL, box, 20u, 20u);
  NVE_CHECK(fill && dst_of(*fill) == box && (src_of(*fill) == Rect{0.0f, 0.0f, 20.0f, 20.0f}));
  const auto contain = place_box(NVE_IMAGE_FIT_CONTAIN, box, 20u, 20u);
  NVE_CHECK(contain && (dst_of(*contain) == Rect{35.0f, 10.0f, 50.0f, 50.0f}));
  const auto cover = place_box(NVE_IMAGE_FIT_COVER, box, 20u, 20u);
  NVE_CHECK(cover && dst_of(*cover) == box && (src_of(*cover) == Rect{0.0f, 5.0f, 20.0f, 10.0f}));
  const auto none = place_box(NVE_IMAGE_FIT_NONE, box, 20u, 20u);
  NVE_CHECK(none && (dst_of(*none) == Rect{50.0f, 25.0f, 20.0f, 20.0f}) && (src_of(*none) == Rect{0.0f, 0.0f, 20.0f, 20.0f}));
  const auto down_small = place_box(NVE_IMAGE_FIT_SCALE_DOWN, box, 20u, 20u);
  NVE_CHECK(down_small && dst_of(*down_small) == dst_of(*none));
  const auto down_big = place_box(NVE_IMAGE_FIT_SCALE_DOWN, box, 400u, 400u);
  NVE_CHECK(down_big && (dst_of(*down_big) == Rect{35.0f, 10.0f, 50.0f, 50.0f}));
  const auto none_big = place_box(NVE_IMAGE_FIT_NONE, box, 400u, 400u);  // centred crop
  NVE_CHECK(none_big && dst_of(*none_big) == box && (src_of(*none_big) == Rect{150.0f, 175.0f, 100.0f, 50.0f}));
  NVE_CHECK(!place_box(NVE_IMAGE_FIT_COVER, Rect{}, 20u, 20u));
  NVE_CHECK(!place_box(NVE_IMAGE_FIT_COVER, box, 0u, 20u) &&
            !nve::media_fit::compute_placement(10.0f, 10.0f, NAN, 50.0f, 20u, 20u, NVE_IMAGE_FIT_COVER));

  // Shadow damage reach: offset + spread + 3 sigma of blur (sigma = blur / 2), outer and painting
  // shadows only (inset and clear ones never reach beyond the box).
  const h::BoxShadow hard{2.0f, 3.0f, 0.0f, 1.0f, h::rgba(0, 0, 0, 128), false};
  const h::BoxShadow soft{0.0f, 4.0f, 8.0f, 0.0f, h::rgba(0, 0, 0, 255), false};
  NVE_CHECK(approx(shadow_reach(std::span(&hard, 1u)), 4.0, 1e-6) && approx(shadow_reach(std::span(&soft, 1u)), 16.0, 1e-6));
  const h::BoxShadow quiet[] = {{0, 0, 40, 0, h::rgba(0, 0, 0), true}, {0, 0, 40, 9, h::rgba(0, 0, 0, 0), false}, soft};
  NVE_CHECK(approx(shadow_reach(quiet), 16.0, 1e-6) && shadow_reach({}) == 0.0f);
}

void test_scene_inputs_and_pointer() {
  const std::vector<uint8_t> png_bytes = {0x89, 'P', 'N', 'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3};
  const std::vector<uint8_t> url = nve::image::encode_image_url("data:image/png;base64,iVBORw0KGgo=");
  const std::vector<uint8_t> bytes = nve::image::encode_image_bytes(png_bytes);
  const std::vector<uint8_t> empty_url = nve::image::encode_image_url("");  // decodes, but names nothing
  const h::BoxShadow shadows[] = {{0.0f, 2.0f, 6.0f, 0.0f, h::rgba(0, 0, 0, 64), false},
                                  {0.0f, 0.0f, 0.0f, 1.0f, h::rgba(255, 0, 0), true}};

  ScriptedApp app;
  h::Nve2Writer& w = app.w;
  w.create(1u);
  w.create(kColumn);
  w.set(kColumn, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_STYLE, NVE_FONT_STYLE_ITALIC);
  (void)w.set_str(kColumn, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_FAMILY, "Inter");
  w.set(kColumn, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_TEXT_DECORATION, NVE_TEXT_DECORATION_UNDERLINE);
  w.set(kColumn, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_COLOR, h::rgba(10, 20, 30));
  w.set(kColumn, NVE_TABLE_TYPOGRAPHY_DESC, NVE_TABLE_TYPOGRAPHY_FONT_WEIGHT, 700u);

  text_node(w, kHeading, "Settings");
  input(w, kEntry, "hi");
  (void)w.set_str(kEntry, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_PLACEHOLDER, "Name");
  w.set(kEntry, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_MAX_LENGTH, 8u);
  input(w, kSecret, "");
  w.set(kSecret, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_INPUT_KIND, NVE_INPUT_KIND_PASSWORD);
  w.set_bool(kSecret, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_MULTILINE, true);  // secure wins
  input(w, kNotes, "line");
  w.set_bool(kNotes, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_MULTILINE, true);
  w.set_bool(kNotes, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_READ_ONLY, true);
  image(w, kImgUrl, 40u, url, NVE_IMAGE_FIT_CONTAIN);
  (void)w.set_str(kImgUrl, NVE_TABLE_IMAGE_DESC, NVE_TABLE_IMAGE_ALT, "Logo");
  image(w, kImgBytes, 41u, bytes, NVE_IMAGE_FIT_COVER);
  image(w, kImgBad, 42u, empty_url, NVE_IMAGE_FIT_COVER);
  w.create(kHidden);  // hidden parent, explicitly visible child
  sized(w, kHidden, 40.0f, 10.0f);
  w.set(kHidden, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_VISIBILITY, NVE_VISIBILITY_HIDDEN);
  text_node(w, kShown, "shown");
  w.set(kShown, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_VISIBILITY, NVE_VISIBILITY_VISIBLE);
  const uint32_t hidden_kids[] = {kShown};
  w.set_children(kHidden, hidden_kids);
  w.create(kLink);
  w.set(kLink, NVE_TABLE_ACCESSIBILITY_DESC, NVE_TABLE_ACCESSIBILITY_ROLE, NVE_ARIA_ROLE_LINK);
  w.set(kLink, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_CURSOR, NVE_CURSOR_KIND_POINTER);
  w.set_bool(kLink, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_FOCUSABLE, true);
  events(w, kLink, {NVE_INTERACTION_EVENT_PRESS});
  sized(w, kLink, 80.0f, 20.0f);
  text_node(w, kLinkText, "Docs");
  const uint32_t link_kids[] = {kLinkText};
  w.set_children(kLink, link_kids);
  w.create(kGrab);
  sized(w, kGrab, 50.0f, 20.0f);
  w.set(kGrab, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_CURSOR, NVE_CURSOR_KIND_GRAB);
  w.create(kHover);
  sized(w, kHover, 50.0f, 20.0f);
  events(w, kHover,
         {NVE_INTERACTION_EVENT_POINTER_ENTER, NVE_INTERACTION_EVENT_POINTER_LEAVE, NVE_INTERACTION_EVENT_POINTER_MOVE});
  w.create(kCard);
  sized(w, kCard, 60.0f, 30.0f);
  w.define_resource(43u, h::kBoxShadowsKind, h::encode_box_shadows(shadows));
  w.set(kCard, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BOX_SHADOWS, 43u);
  w.set_f32(kCard, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_RADIUS, 6.0f);
  w.set_f32(kCard, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_WIDTH, 2.0f);
  w.set(kCard, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BORDER_COLOR, h::rgba(1, 2, 3));
  w.set_f32(kCard, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_OPACITY, 0.5f);
  w.create(kDisabled);  // disabled, with a pressable child: the child takes no presses either
  sized(w, kDisabled, 50.0f, 20.0f);
  events(w, kDisabled, {NVE_INTERACTION_EVENT_PRESS});
  w.set_bool(kDisabled, NVE_TABLE_INTERACTION_DESC, NVE_TABLE_INTERACTION_DISABLED, true);
  w.create(kInsideDisabled);
  sized(w, kInsideDisabled, 20.0f, 10.0f);
  events(w, kInsideDisabled, {NVE_INTERACTION_EVENT_PRESS});
  const uint32_t disabled_kids[] = {kInsideDisabled};
  w.set_children(kDisabled, disabled_kids);
  w.create(kBadLink);  // inert node without press subscription
  sized(w, kBadLink, 80.0f, 20.0f);
  const uint32_t column_kids[] = {kHeading, kEntry, kSecret, kNotes, kImgUrl, kImgBytes, kImgBad,
                                  kHidden, kLink, kGrab, kHover, kCard, kDisabled, kBadLink};
  w.set_children(kColumn, column_kids);
  // Overlapping absolute siblings: the earlier one has the higher z-index, so it paints on top.
  absolute(w, kAbove, 300.0f, 10.0f, 50.0f, 50.0f, 5);
  events(w, kAbove, {NVE_INTERACTION_EVENT_PRESS});
  absolute(w, kBelow, 320.0f, 20.0f, 50.0f, 50.0f, 0);
  events(w, kBelow, {NVE_INTERACTION_EVENT_PRESS});
  const uint32_t root_kids[] = {kColumn, kAbove, kBelow};
  w.set_children(1u, root_kids);
  // Controlled input: the app upper-cases what it receives.
  app.on_event = [](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (!nve::text_input::is_text_input_event(e.ev, NVE_TEXT_INPUT_EVENT_CHANGE) || e.ev.node != kEntry) return;
    std::string upper = e.text;
    for (char& c : upper) c = static_cast<char>(c >= 'a' && c <= 'z' ? c - 32 : c);
    (void)a.w.set_str(kEntry, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, upper);
  };

  const auto host_owner = make_host(WinHostConfig{.width = 480.0f, .height = 900.0f});
  NveWinHost& host = *host_owner;
  nve::host_modules::register_component_plugins(host);
  NVE_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const NveWinVisualTree& tree = host.visual_tree();

  // Kinds and interaction.
  NVE_CHECK(node(host, kHeading).kind == h::NodeKind::Text && node(host, kHeading).text == "Settings");
  NVE_CHECK(node(host, kLink).kind == h::NodeKind::View && node(host, kImgUrl).kind == h::NodeKind::View);
  NVE_CHECK(node(host, kDisabled).interaction.disabled && !node(host, kDisabled).wants(NVE_INTERACTION_EVENT_PRESS));

  // Inherited typography reaches every text-bearing descendant; explicit values win.
  for (const uint32_t id : {kHeading, kLinkText, kEntry}) {
    const TextPaint& t = node(host, id).text_style;
    NVE_CHECK(t.font_style == NVE_FONT_STYLE_ITALIC && t.font_family == "Inter" && t.font_weight == 700u);
    NVE_CHECK(t.text_decoration == NVE_TEXT_DECORATION_UNDERLINE && t.color == h::rgba(10, 20, 30));
  }

  // Text inputs (`nve::text_input_windows` NativeViewComponent plugin): snapshots & dispatch.
#if NVE_MOD_TEXT_INPUT
  NVE_CHECK(nve::text_input_windows::text_input_count(tree) == 3u);
  const auto entry_snap = nve::text_input_windows::text_input_snapshot(tree, kEntry);
  const auto secret_snap = nve::text_input_windows::text_input_snapshot(tree, kSecret);
  const auto notes_snap = nve::text_input_windows::text_input_snapshot(tree, kNotes);
  NVE_CHECK(entry_snap && entry_snap->value == "hi" && entry_snap->placeholder == "Name" &&
            entry_snap->max_length == 8u && !entry_snap->effective_secure());
  NVE_CHECK(secret_snap && secret_snap->effective_secure() && !secret_snap->effective_multiline());  // secure: single-line
  NVE_CHECK(notes_snap && notes_snap->effective_multiline() && notes_snap->read_only);
  NVE_CHECK(host.dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, kEntry, NVE_TEXT_INPUT_EVENT_CHANGE, "hey"));
  const auto entry_after = nve::text_input_windows::text_input_snapshot(tree, kEntry);
  NVE_CHECK(app.last(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_CHANGE)->text == "hey" && entry_after && entry_after->value == "HEY");
  NVE_CHECK(!host.dispatch_table_event_text(NVE_TABLE_TEXT_INPUT_KEY, kEntry, NVE_TEXT_INPUT_EVENT_SUBMIT, "HEY") &&
            app.last(NVE_TABLE_TEXT_INPUT_KEY, NVE_TEXT_INPUT_EVENT_SUBMIT)->text == "HEY");
  (void)host.dispatch_focus(kEntry, true);
  (void)host.dispatch_focus(kEntry, false);
  NVE_CHECK(app.count(NVE_INTERACTION_EVENT_FOCUS, kEntry) == 1u &&
            app.count(NVE_INTERACTION_EVENT_BLUR, kEntry) == 1u);
#endif

  // Images (`nve::image_windows` PaintComponent): URL, inline bytes (content-hash key), empty source.
#if NVE_MOD_IMAGE
  auto* img_comp = dynamic_cast<const nve::image_windows::WinImagePaintComponent*>(
      tree.components().find_paint_by_key(NVE_TABLE_IMAGE_KEY));
  NVE_CHECK(img_comp != nullptr);
  const auto* e_url = img_comp->entry_for(kImgUrl);
  const auto* e_bytes = img_comp->entry_for(kImgBytes);
  const auto* e_bad = img_comp->entry_for(kImgBad);
  NVE_CHECK(e_url != nullptr && e_url->url == "data:image/png;base64,iVBORw0KGgo=" &&
            e_url->cache_key.empty() && e_url->cache_key_view() == e_url->url &&
            e_url->fit == NVE_IMAGE_FIT_CONTAIN);
  NVE_CHECK(e_bytes != nullptr && e_bytes->encoded == png_bytes &&
            e_bytes->cache_key_view().starts_with("bytes:"));
  NVE_CHECK(e_bad != nullptr && e_bad->empty());
#endif
  {
    const auto empty_bytes_wire = nve::image::encode_image_bytes({});
    const auto decoded = nve::image::decode_image_src(empty_bytes_wire);
    NVE_CHECK(decoded.has_value() && decoded->is_encoded_bytes() && decoded->encoded.empty());
  }

  // Box shadows decoded, visual style.
  const WinNodeVisual& card = node(host, kCard);
  NVE_CHECK(card.shadows.size() == 2u && card.shadows[0] == shadows[0] && card.shadows[1].inset);
  NVE_CHECK(card.visual.border_width == 2.0f && card.visual.border_color == h::rgba(1, 2, 3));
  NVE_CHECK(approx(tree.frame_of(kCard)->opacity, 0.5, 1e-6));

  // Visibility: a hidden parent is not painted / hit, its visible child is.
  NVE_CHECK(!tree.frame_of(kHidden)->visible && tree.frame_of(kShown)->visible);
  const auto [hx, hy] = center(host, kHidden);
  const WinNodeVisual* shown_hit = tree.hit_test(hx, hy);
  NVE_CHECK(shown_hit == nullptr || shown_hit->id != kHidden);

  // Z-order: paint order follows z-index; the topmost overlapping node takes the press.
  const std::vector<uint32_t> order = paint_order(host);
  const auto pos = [&order](uint32_t id) { return std::find(order.begin(), order.end(), id) - order.begin(); };
  NVE_CHECK(pos(kBelow) < pos(kAbove) && pos(kColumn) < pos(kBelow));
  NVE_CHECK(host.press_at(330.0f, 30.0f).node_id == kAbove);
  NVE_CHECK(host.press_at(360.0f, 65.0f).node_id == kBelow);
  NVE_CHECK(app.count(NVE_INTERACTION_EVENT_PRESS, kAbove) == 1u &&
            app.count(NVE_INTERACTION_EVENT_PRESS, kBelow) == 1u);
  const auto* press = app.last(NVE_INTERACTION_EVENT_PRESS);
  NVE_CHECK(approx(h::event_payload_f32(press->ev, 0u), 40.0, 0.5) &&
            approx(h::event_payload_f32(press->ev, 1u), 45.0, 0.5));  // node-local

  // A press needs the same target under the button's down and up: dragging off cancels it.
  const size_t above_presses = app.count(NVE_INTERACTION_EVENT_PRESS, kAbove);
  NVE_CHECK(host.pointer_down(330.0f, 30.0f) == kAbove);
  NVE_CHECK(host.pointer_up(5.0f, 5.0f).node_id == 0u &&
            app.count(NVE_INTERACTION_EVENT_PRESS, kAbove) == above_presses);
  NVE_CHECK(host.pointer_down(330.0f, 30.0f) == kAbove && host.pointer_up(335.0f, 35.0f).dispatched);
  NVE_CHECK(host.pointer_up(330.0f, 30.0f).node_id == 0u);  // no matching down

  // Disabled nodes, and everything inside them, take no press.
  const auto [dx, dy] = center(host, kDisabled);
  NVE_CHECK(host.press_at(dx, dy).node_id == 0u);
  const auto [ix, iy] = center(host, kInsideDisabled);
  NVE_CHECK(host.press_target(ix, iy) == 0u && host.press_at(ix, iy).node_id == 0u);
  NVE_CHECK(app.count(NVE_INTERACTION_EVENT_PRESS, kInsideDisabled) == 0u);
  // Pressable link dispatches Press; inert node takes no press.
  const auto [lx, ly] = center(host, kLinkText);
  const PressResult link = host.press_at(lx, ly);
  NVE_CHECK(link.node_id == kLink && link.dispatched);
  const auto [bx, by] = center(host, kBadLink);
  NVE_CHECK(host.press_at(bx, by).node_id == 0u);
  NVE_CHECK(host.cursor_at(bx, by) == NVE_CURSOR_KIND_AUTO);

  // Cursors: explicit kind, POINTER over links, AUTO elsewhere.
  const auto [gx, gy] = center(host, kGrab);
  NVE_CHECK(host.cursor_at(gx, gy) == NVE_CURSOR_KIND_GRAB);
  NVE_CHECK(host.cursor_at(lx, ly) == NVE_CURSOR_KIND_POINTER);
  NVE_CHECK(host.cursor_at(470.0f, 890.0f) == NVE_CURSOR_KIND_AUTO);

  // Hover: enter once, move while inside, leave on exit / window leave.
  const auto [vx, vy] = center(host, kHover);
  host.pointer_move(vx, vy);
  host.pointer_move(vx + 1.0f, vy);
  NVE_CHECK(host.hovered_node() == kHover && app.count(NVE_INTERACTION_EVENT_POINTER_ENTER, kHover) == 1u);
  NVE_CHECK(app.count(NVE_INTERACTION_EVENT_POINTER_MOVE, kHover) == 2u &&
            approx(h::event_payload_f32(app.last(NVE_INTERACTION_EVENT_POINTER_MOVE)->ev, 0u), 26.0, 0.5));
  host.pointer_move(gx, gy);
  NVE_CHECK(host.hovered_node() == 0u && app.count(NVE_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 1u);
  host.pointer_move(vx, vy);
  host.pointer_leave();
  NVE_CHECK(app.count(NVE_INTERACTION_EVENT_POINTER_ENTER, kHover) == 2u &&
            app.count(NVE_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 2u);

  // Geometry-only change (`move`): padding on the column shifts every child; positions follow.
  const float heading_y = abs_rect(host, kHeading).y;
  const WinNodeVisual* heading_view = tree.find(kHeading);
  w.set(kColumn, NVE_TABLE_LAYOUT_DESC, NVE_TABLE_LAYOUT_PADDING_TOP, h::length_points(30.0f));
  flush(host);
  NVE_CHECK(approx(abs_rect(host, kHeading).y, heading_y + 30.0f, 0.5) && tree.find(kHeading) == heading_view);
  // A resource republished under the same id (new bytes) is re-read; an unrelated update is not.
  const std::vector<uint8_t> png2 = {0x89, 'P', 'N', 'G', 0x0D, 0x0A, 0x1A, 0x0A, 7, 7};
  w.define_resource(41u, nve::image::kImageSrcKind, nve::image::encode_image_bytes(png2));
  flush(host);
#if NVE_MOD_IMAGE
  NVE_CHECK(img_comp->entry_for(kImgBytes) != nullptr && img_comp->entry_for(kImgBytes)->encoded == png2);
#endif

  // Damage: an idle frame or a hover with no app change repaints nothing; a change repaints the
  // view's old and new bounds (shadows included), not the surface.
  (void)host.take_damage();
  host.pointer_move(5.0f, 5.0f);
  (void)host.pump();
  NVE_CHECK(host.take_damage().empty());
  const Rect card_rect = abs_rect(host, kCard);
  w.set(kCard, NVE_TABLE_VISUAL_DESC, NVE_TABLE_VISUAL_BACKGROUND, h::rgba(9, 9, 9));
  flush(host);
  const Rect damage = host.take_damage();
  NVE_CHECK(damage.x <= card_rect.x - 1.0f && damage.right() >= card_rect.right() + 1.0f);  // shadow reach
  NVE_CHECK(damage.width < 200.0f && damage.height < 100.0f);

  // Removal drops the view and its text-input registration.
  w.remove(kSecret);
  const uint32_t fewer[] = {kHeading, kEntry,  kNotes, kImgUrl, kImgBytes, kImgBad, kHidden,
                            kLink,    kGrab,   kHover, kCard,   kDisabled, kBadLink};
  w.set_children(kColumn, fewer);
  flush(host);
  NVE_CHECK(tree.find(kSecret) == nullptr);
#if NVE_MOD_TEXT_INPUT
  NVE_CHECK(nve::text_input_windows::text_input_count(tree) == 2u);
#endif
  // A kind change (view -> text input) recreates the view.
  (void)w.set_str(kGrab, NVE_TABLE_TEXT_INPUT_DESC, NVE_TABLE_TEXT_INPUT_VALUE, "now an input");
  flush(host);
#if NVE_MOD_TEXT_INPUT
  NVE_CHECK(nve::text_input_windows::text_input_count(tree) == 3u);
  const auto grab_snap = nve::text_input_windows::text_input_snapshot(tree, kGrab);
  NVE_CHECK(grab_snap && grab_snap->value == "now an input");
#endif
}

}  // namespace

void nve_test_win_media_and_input() {
  test_pure_helpers();
  test_scene_inputs_and_pointer();
}
