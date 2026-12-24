// Windows host model (portable): `nv.canvas` draw lists (resource bytes, generation-driven
// redraws, table detach), scroll containers (wheel -> runtime `scroll_by` -> painted offset +
// Scroll event, edge chaining, programmatic `requested_scroll_*`, scroll-shifted hit testing,
// overflow views, overlay scrollbar thumbs and their drag), paired thin-client lifecycle, and the
// headless window manager.
#include "../helpers.hpp"

#include "../../DirectModules.hpp"
#include <nv/windows/window_manager.hpp>
#include "nv_host_modules.generated.h"
#include <nv/os_modules/win_display_layout.h>
#include <nv/app_scene/windows/shell_core.h>

#include <cmath>

#include <nv/canvas/canvas.hpp>
#include <nv/canvas/draw_list_encoder.hpp>
#if defined(NV_RUNTIME_TEST_HAS_WIRE)
#include <nv/host/testing/loopback_pair_server.hpp>
#endif

#include <atomic>
#include <chrono>
#include <thread>
#include <vector>

namespace {

using namespace nv::win;
using namespace nv::win::test;
using namespace nv::canvas;
namespace h = nv::host;

std::vector<uint8_t> sparkline(float y) {
  const DrawPoint pts[] = {{0.0f, y}, {10.0f, 2.0f}, {20.0f, y}};
  DrawListEncoder e;
  e.clear(DrawColorRgba::rgb(250, 250, 250)).stroke_polyline(pts, 1.5f, DrawColorRgba::rgb(37, 99, 235));
  return e.finish();
}

void test_canvas_nodes() {
  constexpr uint32_t kCanvas = 2u;
  const std::vector<uint8_t> first = sparkline(10.0f);
  NV_CHECK(validate_draw_list(first).ok());

  // Zero-plugin graceful fallback: plain view with zero redraws.
  {
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.create(kCanvas);
    sized(w, kCanvas, 120.0f, 40.0f);
    w.define_resource(5u, kDrawListKind, first);
    w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 5u);
    const uint32_t kids[] = {kCanvas};
    w.set_children(1u, kids);
    const auto host_owner = make_host();
    NV_CHECK(host_owner->attach_interface(&ScriptedApp::get_interface));
    const WinNodeVisual* view = host_owner->visual_tree().find(kCanvas);
    NV_CHECK(view != nullptr && !view->active_paint.any() && view->redraw_count == 0u);
  }

#if NV_MOD_CANVAS
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kCanvas);
  sized(w, kCanvas, 120.0f, 40.0f);
  w.define_resource(5u, kDrawListKind, first);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 5u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 1u);
  const uint32_t kids[] = {kCanvas};
  w.set_children(1u, kids);

  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  nv::host_modules::register_component_plugins(host);
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(app.renders == 1u);
  const WinNodeVisual* view = host.visual_tree().find(kCanvas);
  NV_CHECK(view != nullptr && view->active_paint.any() && view->redraw_count == 1u);
  NV_CHECK(approx(view->local.width, 120.0, 0.01) && approx(view->local.height, 40.0, 0.01));

  // Unrelated change: no redraw.
  w.set(kCanvas, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 1, 1));
  flush(host);
  NV_CHECK(host.visual_tree().find(kCanvas) == view && view->redraw_count == 1u);
  // Same bytes under a new generation: no redraw either.
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 2u);
  flush(host);
  NV_CHECK(view->redraw_count == 1u);
  // New draw list: one redraw with the new bytes.
  const std::vector<uint8_t> second = sparkline(30.0f);
  w.define_resource(6u, kDrawListKind, second);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_DRAW_LIST, 6u);
  w.set(kCanvas, NV_TABLE_CANVAS_DESC, NV_TABLE_CANVAS_GENERATION, 3u);
  w.release_resource(5u);
  flush(host);
  NV_CHECK(view->redraw_count == 2u);
  // Detaching the canvas row turns the node back into a plain view.
  w.detach(kCanvas, NV_TABLE_CANVAS_DESC);
  flush(host);
  const WinNodeVisual* plain = host.visual_tree().find(kCanvas);
  NV_CHECK(plain != nullptr && !plain->active_paint.any());
#endif
}

void test_scroll_containers() {
  constexpr uint32_t kScroll = 2u, kTall = 3u, kButton = 4u, kOverflow = 5u, kWide = 6u, kOuter = 7u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kOuter);  // an outer scroll container the inner one chains to at its edges
  w.attach(kOuter, NV_TABLE_SCROLL_DESC);
  sized(w, kOuter, 320.0f, 200.0f);
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  sized(w, kScroll, 320.0f, 100.0f);
  events(w, kScroll, {NV_SCROLL_EVENT_SCROLL});
  w.create(kTall);
  sized(w, kTall, 320.0f, 300.0f);
  w.create(kButton);  // inside the tall content, 150pt down
  w.set(kButton, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_TOP, h::length_points(150.0f));
  sized(w, kButton, 100.0f, 30.0f);
  events(w, kButton, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t tall_kids[] = {kButton};
  w.set_children(kTall, tall_kids);
  const uint32_t scroll_kids[] = {kTall};
  w.set_children(kScroll, scroll_kids);
  w.create(kOverflow);  // a plain view with horizontal overflow scroll
  w.set(kOverflow, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_SCROLL);
  sized(w, kOverflow, 320.0f, 40.0f);
  w.create(kWide);
  sized(w, kWide, 900.0f, 10.0f);
  const uint32_t wide[] = {kWide};
  w.set_children(kOverflow, wide);
  w.create(8u);  // filler: the outer container overflows by 100pt
  sized(w, 8u, 320.0f, 160.0f);
  const uint32_t outer_kids[] = {kScroll, kOverflow, 8u};
  w.set_children(kOuter, outer_kids);
  const uint32_t kids[] = {kOuter};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 320.0f, .height = 240.0f});
  NvWinHost& host = *host_owner;
  int changes = 0;
  host.set_on_change([&changes] { ++changes; });
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const NvWinVisualTree& tree = host.visual_tree();
  NV_CHECK(node(host, kScroll).scrollable() && node(host, kOverflow).scrollable() && !node(host, kTall).scrollable());
  const auto [cw, ch] = tree.content_size(node(host, kScroll));
  NV_CHECK(approx(cw, 320.0, 0.5) && approx(ch, 300.0, 0.5));
  // The button is below the fold: clipped out, not hit.
  (void)click(host, 50.0f, 160.0f);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kButton) == 0u);

  // Wheel -> the runtime offset, the painted shift, a Scroll event with the content size.
  const int before = changes;
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 120.0f));
  NV_CHECK(changes > before && approx(node(host, kScroll).scroll_y, 120.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 1u);
  const auto* ev = app.last(NV_SCROLL_EVENT_SCROLL);
  NV_CHECK(approx(h::event_payload_f32(ev->ev, 1u), 120.0, 0.5) &&
            approx(h::event_payload_f32(ev->ev, 3u), 300.0, 1.0) &&
            approx(h::event_payload_f32(ev->ev, 2u), 320.0, 1.0));
  float rx = -1.0f, ry = -1.0f;
  NV_CHECK(host.session().runtime().scroll_by(kScroll, 0.0f, 0.0f, &rx, &ry) == NV_RUNTIME_OK);
  NV_CHECK(approx(ry, 120.0, 0.5) && approx(rx, 0.0, 0.01));
  // The scrolled button is now on screen at its shifted position.
  NV_CHECK(approx(abs_rect(host, kButton).y, 150.0 - 120.0, 0.5));
  (void)click(host, 50.0f, 45.0f);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kButton) == 1u);
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_INTERACTION_EVENT_PRESS)->ev, 1u), 45.0, 0.5));  // surface y

  // Clamped at the end of the content (max 200); past it, the wheel chains to the outer container.
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 80.0f));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 200.0, 0.5) && approx(node(host, kOuter).scroll_y, 0.0, 0.5) &&
           app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 2u);
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 40.0f));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 200.0, 0.5) && approx(node(host, kOuter).scroll_y, 40.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 2u);  // the outer one does not subscribe
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, -200.0f));  // back up: inner first
  NV_CHECK(approx(node(host, kScroll).scroll_y, 0.0, 0.5) && approx(node(host, kOuter).scroll_y, 40.0, 0.5));
  NV_CHECK(host.wheel_at(50.0f, 10.0f, 0.0f, -1000.0f));  // inner at top: chains outward
  NV_CHECK(approx(node(host, kOuter).scroll_y, 0.0, 0.5));
  // Single-event overflow chains leftover delta into the outer container.
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 240.0f));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 200.0, 0.5) && approx(node(host, kOuter).scroll_y, 40.0, 0.5));
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, -500.0f));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 0.0, 0.5) && approx(node(host, kOuter).scroll_y, 0.0, 0.5));
  NV_CHECK(!host.wheel_at(50.0f, 10.0f, 0.0f, -10.0f));   // nothing can move
  NV_CHECK(!host.wheel_at(50.0f, 50.0f, NAN, 1.0f));

  // Horizontal overflow view.
  const auto [ox, oy] = center(host, kOverflow);
  NV_CHECK(host.wheel_at(ox, oy, 100.0f, 0.0f) && approx(node(host, kOverflow).scroll_x, 100.0, 0.5));
  NV_CHECK(approx(abs_rect(host, kWide).x, -100.0, 0.5));

  // Programmatic scroll (seq > 0) is applied by the runtime and not echoed as a user Scroll event.
  const size_t scrolls = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 80.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(approx(node(host, kScroll).scroll_y, 80.0, 0.5) && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls);
  NV_CHECK(host.dispatch_scroll(kScroll, 0.0f, 10.0f));  // the user scrolls away; an unrelated frame keeps it
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(9, 9, 9));
  flush(host);
  NV_CHECK(approx(node(host, kScroll).scroll_y, 10.0, 0.5) &&
            app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls + 1u);
  NV_CHECK(!host.dispatch_scroll(99u, 0.0f, 0.0f));
  NV_CHECK(!host.dispatch_scroll(kTall, 0.0f, 10.0f));  // not a scroll container

  // A growing child grows the scroll extent without touching the scroll node.
  w.set(kTall, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(500.0f));
  flush(host);
  NV_CHECK(approx(tree.content_size(node(host, kScroll)).second, 500.0, 0.5));
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 1000.0f) && approx(node(host, kScroll).scroll_y, 400.0, 0.5));

  // ScrollEvent::Prepare: unsubscribed returns false; subscribed dispatches without mutating offset.
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 120.0f, 320.0f, 100.0f));
  events(w, kScroll, {NV_SCROLL_EVENT_SCROLL, NV_SCROLL_EVENT_PREPARE});
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, NAN, 0.0f, 100.0f, 100.0f));
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 0.0f, -1.0f, 100.0f));
  NV_CHECK(host.dispatch_scroll_prepare(kScroll, 0.0f, 120.0f, 320.0f, 100.0f));
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kScroll) == 1u);
  const auto* pev = app.last(NV_SCROLL_EVENT_PREPARE);
  NV_CHECK(approx(h::event_payload_f32(pev->ev, 1u), 120.0, 0.5) &&
            approx(h::event_payload_f32(pev->ev, 2u), 320.0, 0.5) &&
            approx(h::event_payload_f32(pev->ev, 3u), 100.0, 0.5));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 400.0, 0.5));  // offset unchanged

  // User scrolls arriving during `sync_views()` coalesce and drain synchronously (bounded to 2 drains).
  bool mid_sync_injected = false;
  host.set_on_scene_sync([&](const h::RuntimeSceneGuard&) {
    if (!mid_sync_injected) {
      mid_sync_injected = true;
      NV_CHECK(host.dispatch_scroll(kScroll, 0.0f, 35.0f));
      NV_CHECK(host.dispatch_scroll(kScroll, 0.0f, 65.0f));  // coalesces over 35.0
    }
  });
  const size_t scrolls_before_mid = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 2, 3));
  flush(host);
  NV_CHECK(mid_sync_injected);
  NV_CHECK(approx(node(host, kScroll).scroll_y, 65.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_mid + 1u);
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), 65.0, 0.5));

  // Unbounded re-entrant scroll queueing during sync terminates at `PendingScrollQueue::kMaxDrains` (2).
  int sync_callbacks = 0;
  host.set_on_scene_sync([&](const h::RuntimeSceneGuard&) {
    ++sync_callbacks;
    (void)host.dispatch_scroll(kScroll, 0.0f, static_cast<float>(sync_callbacks * 10));
  });
  const size_t scrolls_before_cap = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(4, 5, 6));
  flush(host);
  host.set_on_scene_sync({});
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) ==
           scrolls_before_cap + static_cast<size_t>(h::PendingScrollQueue::kMaxDrains));

  // Disabled target & disabled ancestor reject dispatch_scroll_prepare; wheel emits lookahead prepare.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 120.0f, 320.0f, 100.0f));
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_bool(kOuter, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  NV_CHECK(!host.dispatch_scroll_prepare(kScroll, 0.0f, 120.0f, 320.0f, 100.0f));
  w.set_bool(kOuter, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_f32(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 0.0f);
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 7u);
  flush(host);
  const size_t preps_before_wheel = app.count(NV_SCROLL_EVENT_PREPARE, kScroll);
  NV_CHECK(host.wheel_at(50.0f, 50.0f, 0.0f, 60.0f));
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kScroll) == preps_before_wheel + 1u);

  // Programmatic requested_scroll_seq seek during sync erases stale mid-sync pending_scrolls_.
  bool seek_mid_injected = false;
  host.set_on_scene_sync([&](const h::RuntimeSceneGuard&) {
    if (!seek_mid_injected) {
      seek_mid_injected = true;
      (void)host.dispatch_scroll(kScroll, 0.0f, 35.0f);
    }
  });
  const size_t scrolls_before_seek = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 150.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 8u);
  flush(host);
  host.set_on_scene_sync({});
  NV_CHECK(seek_mid_injected);
  NV_CHECK(approx(node(host, kScroll).scroll_y, 150.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == scrolls_before_seek);

  // on_change_ and on_post_sync_ are deduplicated when drain_pending_scrolls triggers an inner sync_views.
  int post_syncs = 0;
  host.set_on_post_sync([&post_syncs] { ++post_syncs; });
  bool dedup_injected = false;
  host.set_on_scene_sync([&](const h::RuntimeSceneGuard&) {
    if (!dedup_injected) {
      dedup_injected = true;
      (void)host.dispatch_scroll(kScroll, 0.0f, 75.0f);
    }
  });
  const int changes_before_dedup = changes;
  w.set(kTall, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(7, 8, 9));
  flush(host);
  host.set_on_scene_sync({});
  host.set_on_post_sync({});
  NV_CHECK(dedup_injected && approx(node(host, kScroll).scroll_y, 75.0, 0.5));
  NV_CHECK(post_syncs == 1);
  NV_CHECK(changes >= changes_before_dedup + 1 && changes <= changes_before_dedup + 2);
}

/// Overlay scrollbar thumbs: the shared `nv_scrollbar_*` geometry, thumb drag (clamped, Scroll
/// events, no pointer events), track jump, `Scrollbars::Never`, and the container vanishing mid-drag.
void test_scrollbar_thumbs() {
  constexpr uint32_t kScroll = 2u, kTall = 3u, kPlain = 4u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  sized(w, kScroll, 200.0f, 100.0f);
  events(w, kScroll, {NV_SCROLL_EVENT_SCROLL});
  w.create(kTall);
  sized(w, kTall, 200.0f, 400.0f);
  events(w, kTall, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t scroll_kids[] = {kTall};
  w.set_children(kScroll, scroll_kids);
  w.create(kPlain);  // below the container: no bar
  sized(w, kPlain, 200.0f, 50.0f);
  const uint32_t kids[] = {kScroll, kPlain};
  w.set_children(1u, kids);
  const auto host_owner = make_host(WinHostConfig{.width = 200.0f, .height = 200.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  const NvWinVisualTree& tree = host.visual_tree();
  NV_CHECK(node(host, kScroll).shows_scrollbars() && !node(host, kTall).shows_scrollbars());
  NV_CHECK(h::scrollbar_thumb_rgba() == h::rgba(148, 163, 184, 150));
  // track = 100 - 2 * 3 = 94, thumb = 94 * 100 / 400 = 23.5 hugging the right edge; travel 70.5 -> 300.
  h::ScrollbarThumbs t = tree.scrollbar_thumbs(node(host, kScroll), abs_rect(host, kScroll));
  NV_CHECK(t.has_vertical() && !t.has_horizontal());
  NV_CHECK(approx(t.vertical.x, 191.0, 0.01) && approx(t.vertical.y, 3.0, 0.01) &&
            approx(t.vertical.width, 6.0, 0.01) && approx(t.vertical.height, 23.5, 0.01));

  auto mouse = [&](NvInteractionEvent kind, float x, float y, uint16_t buttons) -> uint32_t {
    return host.pointer(kind, x, y, 1u, NV_POINTER_TYPE_MOUSE, 0u, buttons);
  };
  auto consumed = [](uint32_t outcome) { return (outcome & NV_POINTER_OUTCOME_CONSUMED) != 0u; };

  // Off the bar, or over a view without one: the press goes to the normal pointer stage.
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_DOWN, 100.0f, 10.0f, 1u)));
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_UP, 100.0f, 10.0f, 0u)));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kTall) == 1u);
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_DOWN, 194.0f, 120.0f, 1u)));
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_UP, 194.0f, 120.0f, 0u)));

  // A press on the thumb does not move it; dragging maps thumb travel onto the scroll range.
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_DOWN, 194.0f, 10.0f, 1u)));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 0.0, 0.01) && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 0u);
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_MOVE, 194.0f, 10.0f + 35.25f, 1u)));
  NV_CHECK(approx(node(host, kScroll).scroll_y, 150.0, 0.5) && app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == 1u);
  NV_CHECK(approx(tree.scrollbar_thumbs(node(host, kScroll), abs_rect(host, kScroll)).vertical.y, 38.25, 0.5));
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_MOVE, 0.0f, 500.0f, 1u)) &&
           approx(node(host, kScroll).scroll_y, 300.0, 0.5));  // clamped
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_MOVE, 194.0f, -500.0f, 1u)) &&
           approx(node(host, kScroll).scroll_y, 0.0, 0.5));
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_UP, 194.0f, 50.0f, 0u)));
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_MOVE, 194.0f, 60.0f, 0u)));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kTall) == 1u);  // thumb drag emitted no Press

  // A track press centres the thumb on it (centre 14.75 -> 50: 35.25 of travel), then drags on.
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_DOWN, 194.0f, 50.0f, 1u)) &&
           approx(node(host, kScroll).scroll_y, 150.0, 0.5));
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_MOVE, 194.0f, 50.0f - 35.25f, 1u)) &&
           approx(node(host, kScroll).scroll_y, 0.0, 0.5));
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_UP, 194.0f, 14.75f, 0u)));

  // Touch thumb drag works through the same core pointer stage (`WM_POINTER` parity).
  NV_CHECK(consumed(host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 194.0f, 10.0f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 1u)));
  NV_CHECK(consumed(host.pointer(NV_INTERACTION_EVENT_POINTER_MOVE, 194.0f, 10.0f + 35.25f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 1u)) &&
           approx(node(host, kScroll).scroll_y, 150.0, 0.5));
  NV_CHECK(consumed(host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 194.0f, 10.0f + 35.25f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 0u)));

  NV_CHECK(host.dispatch_scroll(kScroll, 0.0f, 300.0f));
  t = tree.scrollbar_thumbs(node(host, kScroll), abs_rect(host, kScroll));
  NV_CHECK(approx(t.vertical.y, 3.0 + 70.5, 0.01));

  // `Scrollbars::Never` hides the thumbs and their drag.
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_SCROLLBARS, NV_SCROLLBARS_NEVER);
  flush(host);
  NV_CHECK(!node(host, kScroll).shows_scrollbars());
  NV_CHECK(!tree.scrollbar_thumbs(node(host, kScroll), abs_rect(host, kScroll)).any());
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_DOWN, 194.0f, 80.0f, 1u)));
  (void)mouse(NV_INTERACTION_EVENT_POINTER_UP, 194.0f, 80.0f, 0u);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_SCROLLBARS, NV_SCROLLBARS_AUTO);
  flush(host);

  // The container vanishing mid-drag ends the drag (the thumb sits at the end: 73.5..97).
  NV_CHECK(consumed(mouse(NV_INTERACTION_EVENT_POINTER_DOWN, 194.0f, 80.0f, 1u)));
  w.remove(kScroll);
  const uint32_t only_plain[] = {kPlain};
  w.set_children(1u, only_plain);
  flush(host);
  NV_CHECK(!consumed(mouse(NV_INTERACTION_EVENT_POINTER_MOVE, 194.0f, 20.0f, 1u)));
  (void)mouse(NV_INTERACTION_EVENT_POINTER_UP, 194.0f, 20.0f, 0u);
}

void test_paired_lifecycle() {
  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  std::string error;
  NV_CHECK(!host.connect_paired("not a uri", "token", &error) && !error.empty());
  NV_CHECK(!host.is_paired() && !host.is_loaded());
  // A well-formed endpoint connects in the background; nothing listens, so it never pairs.
  error.clear();
  if (host.connect_paired("nv://127.0.0.1:9", "token", &error)) {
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
  NV_CHECK(node(host, 2u).text == "local again");
}

#if defined(NV_RUNTIME_TEST_HAS_WIRE)
/// Live paired thin client against an in-process `nv dev` server: frames arrive, the wake
/// poster fires (from the network thread), pumping mirrors them, and a later frame updates the
/// label in place.
void test_paired_round_trip() {
  h::testing::LoopbackPairServer server;
  NV_CHECK(server.listening());
  const auto frame = [](uint64_t id, std::string_view label) {
    h::Nv02Writer w;  // a full keyframe each time
    w.create(1u);
    text_node(w, 2u, label);
    const uint32_t kids[] = {2u};
    w.set_children(1u, kids);
    const std::span<const uint8_t> bytes = w.finish(id);
    return std::vector<uint8_t>(bytes.begin(), bytes.end());
  };
  server.send_keyframe(frame(1u, "Paired 1"));

  const auto host_owner = make_host();
  NvWinHost& host = *host_owner;
  std::atomic<int> wakes{0};
  host.set_wake_poster([&wakes] { wakes.fetch_add(1, std::memory_order_relaxed); });
  std::string error;
  NV_CHECK(host.connect_paired(server.uri(), "win-token", &error));
  const auto shows = [&host](std::string_view label) {
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
    while (std::chrono::steady_clock::now() < deadline) {
      (void)host.pump();
      const WinNodeVisual* v = host.visual_tree().find(2u);
      if (v != nullptr && v->text == label) return true;
      std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    return false;
  };
  NV_CHECK(shows("Paired 1"));
  NV_CHECK(server.paired() && host.is_paired() && host.is_loaded() && wakes.load() > 0);
  const int wakes_before = wakes.load();
  server.send_keyframe(frame(2u, "Paired 2"));
  NV_CHECK(shows("Paired 2") && wakes.load() > wakes_before);
  host.set_wake_poster({});
  host.disconnect_paired();
  NV_CHECK(!host.is_paired());
}
#endif

void test_window_manager() {
  NvWinWindowManager mgr;
  bool allow_primary = false;
  std::vector<uint32_t> closed_order;
  int all_closed_calls = 0;
  mgr.set_should_close_callback([&](uint32_t sid) { return sid == 1u ? allow_primary : true; });
  mgr.set_on_window_closed_callback([&](uint32_t sid) { closed_order.push_back(sid); });
  mgr.set_on_all_windows_closed_callback([&]() { ++all_closed_calls; });

  NvWinHost* h1 = mgr.open_headless_window({.surface_id = 1u, .title = "Primary", .width = 640, .height = 420});
  NvWinHost* h2 = mgr.open_headless_window({.surface_id = 2u, .title = "Inspector", .width = 360, .height = 300});
  NV_CHECK(h1 != nullptr && h2 != nullptr && h1 != h2 && h2->surface_id() == 2u);
  NV_CHECK(mgr.window_count() == 2u && mgr.focused_surface_id() == 2u && mgr.host_for_surface(1u) == h1);
  NV_CHECK(mgr.open_headless_window({.surface_id = 1u, .title = "Dup"}) == nullptr);
  NV_CHECK(mgr.open_headless_window({.surface_id = 0u}) == nullptr);
  NV_CHECK(mgr.open_headless_window({.surface_id = 9u, .parent_surface_id = 42u}) == nullptr);

  NV_CHECK(mgr.set_title(1u, "Primary — Renamed") && mgr.spec_for_surface(1u)->title == "Primary — Renamed");
  NV_CHECK(mgr.set_bounds(1u, 40, 50, 800, 500) && !mgr.set_bounds(1u, 0, 0, 0, 10));
  NV_CHECK(mgr.spec_for_surface(1u)->width == 800 && h1->config().width == 800.0f && h1->config().height == 500.0f);

  NvWinHost* h3 = mgr.open_headless_window(
      {.surface_id = 3u, .title = "Modal", .width = 320, .height = 180, .parent_surface_id = 1u, .modal = true});
  NvWinHost* h4 = mgr.open_headless_window({.surface_id = 4u,
                                             .title = "Popover",
                                             .width = 200,
                                             .height = 120,
                                             .parent_surface_id = 3u,
                                             .cascade_close = true});
  NV_CHECK(h3 != nullptr && h4 != nullptr && mgr.active_modal_blocker(1u) == 3u);
  NV_CHECK(!mgr.focus_window(1u) && mgr.focus_window(2u) && mgr.focused_surface_id() == 2u);

  NV_CHECK(!mgr.request_close(1u) && mgr.window_count() == 4u && !mgr.quit_posted());
  allow_primary = true;
  NV_CHECK(mgr.request_close(1u));
  NV_CHECK(mgr.window_count() == 1u && !mgr.quit_posted() && all_closed_calls == 0);
  NV_CHECK((closed_order == std::vector<uint32_t>{4u, 3u, 1u}));
  NV_CHECK(mgr.request_close(2u) && mgr.window_count() == 0u && mgr.quit_posted() && all_closed_calls == 1);
  NV_CHECK(!mgr.request_close(2u) && mgr.host_for_surface(2u) == nullptr);

  // Accessory/Adaptive residency + Headless controller + hibernation + ToggleDebounce + AppScene Direct-FFI.
  NvWinWindowManager resident;
  resident.set_presence(2u /* Accessory */);
  NvWinHost* ctrl = resident.open_headless_controller(1u);
  NV_CHECK(ctrl != nullptr && resident.visible_window_count() == 0u);
  NV_CHECK(!resident.should_exit_on_last_window_closed());
  NvWinHost* fly = resident.open_headless_window({
      .surface_id = 2u,
      .title = "Flyout",
      .width = 320,
      .height = 240,
      .borderless_flyout = true,
      .transient_dismiss = true,
      .hibernate_on_dismiss = true,
      .intrinsic_sizing = true,
  });
  NV_CHECK(fly != nullptr && resident.visible_window_count() == 1u);
  NV_CHECK(resident.measure_and_resize_flyout(2u, NvWmRect{0.0f, 0.0f, 1920.0f, 1040.0f}));
  NV_CHECK(resident.hibernate_window(2u) && resident.visible_window_count() == 0u);
  NV_CHECK(!resident.quit_posted());
  NV_CHECK(resident.show_window(2u) && resident.visible_window_count() == 1u);
  NV_CHECK(resident.close_window(2u) && !resident.quit_posted());

  // B6: Win32 PMv2 stitched multi-monitor logical <-> physical coordinate roundtrip:
  // (1) Single-monitor 200% HiDPI, (2) Mixed-DPI 100% + 200% dual-monitor (zero overlap!),
  // (3) Negative-origin 150% secondary monitor on left.
  {
    NvWinRawMonitor single200[1]{};
    single200[0] = {0, 0, 3840, 2160, 0, 0, 3840, 2080, 192u, 1u, 1u};
    NvWinLogicalMonitor log200[1]{};
    nv_win_layout_monitors(single200, 1u, log200);
    NV_CHECK(std::abs(log200[0].bounds_width - 1920.0f) < 0.5f);
    NV_CHECK(std::abs(log200[0].work_height - 1040.0f) < 0.5f);
    float tx = 0, ty = 0, tw = 0, th = 0, ts = 0;
    uint32_t tdid = 0;
    nv_win_phys_rect_to_logical(log200, 1u, 3600, 2088, 3648, 2160, &tx, &ty, &tw, &th, &ts, &tdid);
    NV_CHECK(std::abs(tx - 1800.0f) < 0.5f && std::abs(ty - 1044.0f) < 0.5f &&
              std::abs(tw - 24.0f) < 0.5f && std::abs(th - 36.0f) < 0.5f && std::abs(ts - 2.0f) < 0.01f);
    const auto placed = nv::host::compute_flyout_rect(
        NvWmRect{tx, ty, tw, th}, 300.0f, 400.0f,
        NvWmRect{log200[0].work_x, log200[0].work_y, log200[0].work_width, log200[0].work_height},
        0u, 2u /* Bottom taskbar */, 6.0f, 8.0f);
    int32_t px = 0, py = 0, pw = 0, ph = 0;
    uint32_t pdpi = 0;
    nv_win_logical_rect_to_phys(log200, 1u, placed.rect.x, placed.rect.y,
                                 placed.rect.width, placed.rect.height, &px, &py, &pw, &ph, &pdpi);
    NV_CHECK(pdpi == 192u && pw == 600 && ph == 800);
    NV_CHECK(py + ph == 2076);  // 2088 - 12px (6 DIPs * 2.0x)

    // Mixed-DPI dual-monitor: Primary 100% [0..1920] + Secondary 200% [1920..5760].
    NvWinRawMonitor dual[2]{};
    dual[0] = {0, 0, 1920, 1080, 0, 0, 1920, 1040, 96u, 1u, 1u};
    dual[1] = {1920, 0, 5760, 2160, 1920, 0, 5760, 2080, 192u, 2u, 0u};
    NvWinLogicalMonitor log_dual[2]{};
    nv_win_layout_monitors(dual, 2u, log_dual);
    NV_CHECK(std::abs(log_dual[0].bounds_x - 0.0f) < 0.5f &&
              std::abs(log_dual[0].bounds_width - 1920.0f) < 0.5f);
    NV_CHECK(std::abs(log_dual[1].bounds_x - 1920.0f) < 0.5f &&
              std::abs(log_dual[1].bounds_width - 1920.0f) < 0.5f);  // ZERO overlap!
    nv_win_phys_rect_to_logical(log_dual, 2u, 5500, 2088, 5548, 2160, &tx, &ty, &tw, &th, &ts, &tdid);
    NV_CHECK(tdid == 2u && std::abs(ts - 2.0f) < 0.01f && tx > 1920.0f);
    const auto p2 = nv::host::compute_flyout_rect(
        NvWmRect{tx, ty, tw, th}, 300.0f, 400.0f,
        NvWmRect{log_dual[1].work_x, log_dual[1].work_y, log_dual[1].work_width, log_dual[1].work_height},
        0u, 2u, 6.0f, 8.0f);
    nv_win_logical_rect_to_phys(log_dual, 2u, p2.rect.x, p2.rect.y, p2.rect.width, p2.rect.height,
                                 &px, &py, &pw, &ph, &pdpi);
    NV_CHECK(pdpi == 192u && px >= 1920 && px + pw <= 5760 && pw == 600 && ph == 800);
    NV_CHECK(py + ph == 2076);

    // Negative-origin 150% secondary on left [-2880..0].
    NvAsWinDisplayInfo disp{};
    nv_as_win_convert_monitor_rect(-2880, 0, 0, 1620, -2880, 0, 0, 1560, 144u, 0u, 2u, &disp);
    NV_CHECK(disp.display_id == 2u && disp.is_primary == 0u);
    NV_CHECK(std::abs(disp.scale_factor - 1.5f) < 0.01f);
    NV_CHECK(std::abs(disp.bounds_x - (-1920.0f)) < 0.5f && std::abs(disp.bounds_width - 1920.0f) < 0.5f);
    NV_CHECK(std::abs(disp.work_height - 1040.0f) < 0.5f);
  }

  // M1, M2, M5, M6, M8: Unified WinAppSceneHost + NvWinWindowManager end-to-end checks.
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NvWinDirectModules mods;
  NV_CHECK(mods.register_all(api));
  NV_CHECK(api->get_host_ops(NV_MOD_APP_SCENE_SERVICE_ID, NV_MOD_APP_SCENE_SCHEMA_HASH,
                              sizeof(NvModAppSceneHostOps)) != nullptr);
  const NvSurfaceToken tok{1u, 1u};
  const auto caps = mods.app_scene().capabilities(tok);
  NV_CHECK(caps.supportsMultiSurface && caps.supportsAccessoryMode && caps.supportsAnchoredFlyout &&
            !caps.supportsBackdropMaterial);  // M5: honest capability

  // M5: setAppBadge rejects control characters and oversized (>64B) strings.
  bool rejected_ctrl = false;
  try {
    mods.app_scene().setAppBadge(tok, std::string("bad\nlabel"));
  } catch (const nv::host::DirectError& e) {
    rejected_ctrl = (e.code() == NV_MOD_INVALID_ARG);
  }
  NV_CHECK(rejected_ctrl);
  bool rejected_long = false;
  try {
    mods.app_scene().setAppBadge(tok, std::string(65u, '9'));
  } catch (const nv::host::DirectError& e) {
    rejected_long = (e.code() == NV_MOD_INVALID_ARG);
  }
  NV_CHECK(rejected_long);

  // Bind single shared WindowManagerHost + ToggleDebounce.
  NvWinWindowManager bound_wm;
  std::vector<std::pair<uint32_t, uint8_t>> lifecycle_log;
  auto event_cb = [](void* ctx, NvSurfaceToken, NvHostServiceId sid, uint32_t eid, uint32_t,
                     const uint8_t* ptr, size_t len) noexcept -> int32_t {
    if (ctx == nullptr || sid != NV_MOD_APP_SCENE_SERVICE_ID ||
        eid != NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE || ptr == nullptr || len < 5u) {
      return NV_MOD_OK;
    }
    nv::host::WireReader r(std::span<const uint8_t>(ptr, len));
    const uint32_t surf = r.read_u32();
    const uint8_t kind = r.read_u8();
    if (r.ok()) {
      static_cast<std::vector<std::pair<uint32_t, uint8_t>>*>(ctx)->emplace_back(surf, kind);
    }
    return NV_MOD_OK;
  };
  mods.app_scene().set_event_sink(NvDirectEventSink{&lifecycle_log, event_cb});
  mods.app_scene().set_target_surface(tok);
  mods.app_scene().bind_window_manager(&bound_wm.wm(), &bound_wm.toggle_debounce());

  int set_bounds_calls = 0;
  nv::app_scene::SceneHostCallbacks cbs{};
  cbs.on_realize_surface = [&](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec,
                               const nv::hybrid::ScreenRect& b) {
    const auto p = nv::app_scene::to_shell_params(sid, spec, b, "Win");
    auto ws = nv::app_scene::convert_shell_params<WinManagedWindowSpec>(
        p, [](const std::string& t) { return t; });
    ws.preferred_edge = p.preferred_edge;
    (void)bound_wm.open_headless_window(ws, /*sync_wm=*/false);
  };
  cbs.on_show_surface = [&](uint32_t sid, const nv::hybrid::ScreenRect& b) {
    (void)bound_wm.show_window(sid, NvWmRect{b.x, b.y, b.width, b.height}, /*sync_wm=*/false);
  };
  cbs.on_hibernate_surface = [&](uint32_t sid) { (void)bound_wm.hibernate_window(sid, false); };
  cbs.on_close_surface = [&](uint32_t sid) { bound_wm.teardown_managed_surface(sid); };
  cbs.on_set_bounds = [&](uint32_t sid, const nv::hybrid::ScreenRect& b) {
    ++set_bounds_calls;
    (void)bound_wm.set_bounds(sid, static_cast<int>(std::lround(b.x)),
                              static_cast<int>(std::lround(b.y)),
                              std::max(1, static_cast<int>(std::lround(b.width))),
                              std::max(1, static_cast<int>(std::lround(b.height))), false);
  };
  mods.app_scene().set_callbacks(std::move(cbs));
  bound_wm.set_os_close_handler([&](uint32_t sid) {
    return mods.app_scene().handle_os_close_request(sid);
  });

  mods.app_scene().setAppPresence(tok, nv::hybrid::AppPresence::Adaptive);
  NV_CHECK(!mods.app_scene().should_exit_on_last_window_closed());
  const auto displays = mods.app_scene().listDisplays(tok);
  NV_CHECK(!displays.empty());
  // A tray icon in a 36 px task bar at the bottom of the display this machine has.
  const auto& display = displays.front();
  const float tray_y = display.boundsY + display.boundsHeight - 36.0f;
  const float tray_x = display.boundsX + display.boundsWidth - 120.0f;
  mods.app_scene().set_clock_override_ns(1'000'000'000ull);
  nv::hybrid::SurfaceOpenSpec fspec{};
  fspec.surfaceKey = "popover";
  fspec.singleton = true;
  fspec.role = nv::hybrid::SurfaceRole::AnchoredFlyout;
  fspec.initialBounds = nv::hybrid::ScreenRect{0.0f, 0.0f, 300.0f, 400.0f};
  fspec.anchorKind = nv::hybrid::FlyoutAnchorKind::StatusItem;
  fspec.anchorId = 1u;
  fspec.anchorRect = nv::hybrid::ScreenRect{tray_x, tray_y, 24.0f, 36.0f};
  fspec.preferredEdge = nv::hybrid::FlyoutEdge::Top;
  fspec.chrome = nv::hybrid::FlyoutChrome::FloatingPanel;
  fspec.sizing = nv::hybrid::FlyoutSizing::Intrinsic;
  fspec.dismiss = nv::hybrid::DismissPolicy::Transient;
  fspec.material = nv::hybrid::SurfaceMaterial::PopoverVibrancy;
  fspec.hibernateOnDismiss = true;
  const auto opened = mods.app_scene().toggleSurface(tok, fspec);
  NV_CHECK(opened.has_value() && *opened >= 2u && bound_wm.window_count() == 1u);
  NV_CHECK(mods.app_scene().pending_wm_event_count() == 0u);  // M2

  // M6: Intrinsic resize of bottom-anchored flyout grows UPWARD flush with anchor gap (no gap!).
  const auto grown = mods.app_scene().reposition_intrinsic_flyout(*opened, 320.0f, 500.0f);
  NV_CHECK(grown.has_value() && std::abs(grown->height - 500.0f) < 0.5f);
  NV_CHECK(std::abs((grown->y + grown->height) - (tray_y - 6.0f)) <= 10.0f);

  // M1: Re-opening already-visible singleton flyout with new anchor invokes `on_set_bounds`.
  fspec.anchorRect = nv::hybrid::ScreenRect{tray_x - 200.0f, tray_y, 24.0f, 36.0f};
  NV_CHECK(mods.app_scene().openSurface(tok, fspec) == *opened && set_bounds_calls >= 1);

  // Dismissing records ToggleDebounce: clicking tray 50 ms later is suppressed, 250 ms later reopens!
  lifecycle_log.clear();
  mods.app_scene().notify_flyout_dismissed(*opened, nv::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                           std::nullopt, 1'000'000'000ull);
  NV_CHECK(!lifecycle_log.empty() &&
            lifecycle_log[0].second ==
                static_cast<uint8_t>(nv::hybrid::SurfaceLifecycleKind::DismissedOutside));
  mods.app_scene().set_clock_override_ns(1'050'000'000ull);
  NV_CHECK(!mods.app_scene().toggleSurface(tok, fspec).has_value());
  mods.app_scene().set_clock_override_ns(1'250'000'000ull);
  const auto reopened = mods.app_scene().toggleSurface(tok, fspec);
  NV_CHECK(reopened.has_value() && *reopened == *opened);

  // M1: OS close-veto (`CloseRequested` -> `respondCloseRequest`) on secondary window.
  nv::hybrid::SurfaceOpenSpec sec{};
  sec.surfaceKey = "prefs";
  sec.role = nv::hybrid::SurfaceRole::Secondary;
  sec.title = "Preferences";
  sec.initialBounds = nv::hybrid::ScreenRect{100.0f, 100.0f, 400.0f, 300.0f};
  const uint32_t sec_sid = mods.app_scene().openSurface(tok, sec);
  lifecycle_log.clear();
  NV_CHECK(!bound_wm.request_close(sec_sid));  // vetoed pending respondCloseRequest
  NV_CHECK(bound_wm.host_for_surface(sec_sid) != nullptr);
  NV_CHECK(!lifecycle_log.empty() &&
            lifecycle_log.back().second ==
                static_cast<uint8_t>(nv::hybrid::SurfaceLifecycleKind::CloseRequested));
  mods.app_scene().respondCloseRequest(tok, sec_sid, true);
  NV_CHECK(bound_wm.host_for_surface(sec_sid) == nullptr);
  NV_CHECK(mods.app_scene().pending_wm_event_count() == 0u);

  mods.app_scene().set_callbacks({});
  bound_wm.close_all();
  mods.app_scene().bind_window_manager(nullptr, nullptr);
  mods.unregister_all();
}

void test_scroll_paging_and_snap() {
  constexpr uint32_t kScroll = 2u, kContent = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  sized(w, kScroll, 300.0f, 100.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  events(w, kScroll, {NV_SCROLL_EVENT_SCROLL, NV_SCROLL_EVENT_SNAP});
  w.create(kContent);
  sized(w, kContent, 900.0f, 100.0f);
  const uint32_t sc_kids[] = {kContent};
  w.set_children(kScroll, sc_kids);
  const uint32_t kids[] = {kScroll};
  w.set_children(1u, kids);

  const auto host_owner = make_host(WinHostConfig{.width = 300.0f, .height = 100.0f});
  NvWinHost& host = *host_owner;
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));

  // 1. Paging + Snap listener: wheel scroll to 180 queues pending snap; settling snaps to 300 and emits SNAP.
  app.events.clear();
  NV_CHECK(host.wheel_at(150.0f, 50.0f, 180.0f, 0.0f));
  NV_CHECK(host.pending_scroll_snap_node() == kScroll);
  NV_CHECK(host.settle_pending_scroll_snap());
  NV_CHECK(host.pending_scroll_snap_node() == 0u);
  NV_CHECK(approx(node(host, kScroll).scroll_x, 300.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 1u);
  const auto* snap_ev = app.last(NV_SCROLL_EVENT_SNAP);
  NV_CHECK(snap_ev != nullptr && approx(h::event_payload_f32(snap_ev->ev, 0u), 300.0, 0.5) &&
           approx(h::event_payload_f32(snap_ev->ev, 2u), 900.0, 0.5));

  // 2. Programmatic scroll (`dispatch_scroll` / `requested_scroll_seq`) emits zero snap events.
  app.events.clear();
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 600.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(approx(node(host, kScroll).scroll_x, 600.0, 0.5));
  NV_CHECK(host.pending_scroll_snap_node() == 0u);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 3. Paging without SNAP listener still snaps visually, emits zero snap events.
  events(w, kScroll, {NV_SCROLL_EVENT_SCROLL});
  flush(host);
  app.events.clear();
  NV_CHECK(host.wheel_at(150.0f, 50.0f, -180.0f, 0.0f));  // 600 -> 420 -> settles to 300
  NV_CHECK(host.settle_pending_scroll_snap());
  NV_CHECK(approx(node(host, kScroll).scroll_x, 300.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 4. Non-paging with SNAP listener neither queues snap nor emits snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, false);
  events(w, kScroll, {NV_SCROLL_EVENT_SCROLL, NV_SCROLL_EVENT_SNAP});
  flush(host);
  app.events.clear();
  NV_CHECK(host.wheel_at(150.0f, 50.0f, 120.0f, 0.0f));  // 300 -> 420
  NV_CHECK(host.pending_scroll_snap_node() == 0u);
  NV_CHECK(!host.settle_scroll_snap(kScroll));
  NV_CHECK(approx(node(host, kScroll).scroll_x, 420.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 5. Disabled paging container with SNAP listener emits zero snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(host);
  app.events.clear();
  (void)host.wheel_at(150.0f, 50.0f, 60.0f, 0.0f);
  NV_CHECK(host.pending_scroll_snap_node() == 0u);
  NV_CHECK(!host.settle_scroll_snap(kScroll));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 6. Declarative `requested_scroll_seq` cancels `pending_scroll_snap_node()` (even targeting same offset)
  //    and cancels any armed drag snap candidate.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(host);
  app.events.clear();
  NV_CHECK(host.wheel_at(150.0f, 50.0f, 180.0f, 0.0f));
  NV_CHECK(host.pending_scroll_snap_node() == kScroll);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 180.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 3u);
  flush(host);
  NV_CHECK(host.pending_scroll_snap_node() == 0u);
  NV_CHECK(!host.settle_pending_scroll_snap());
  NV_CHECK(approx(node(host, kScroll).scroll_x, 180.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 7. Programmatic `requested_scroll_seq` triggered inside `wheel_at` / `pointer` handler does NOT arm snap.
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 4u);
  events(w, kScroll, {NV_INTERACTION_EVENT_POINTER_DOWN, NV_INTERACTION_EVENT_POINTER_MOVE, NV_INTERACTION_EVENT_POINTER_UP});
  flush(host);
  uint32_t next_seq = 5u;
  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kScroll && h::is_scroll_event(e.ev, NV_SCROLL_EVENT_SCROLL)) {
      a.w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 180.0f);
      a.w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
    }
  };
  app.events.clear();
  NV_CHECK(host.wheel_at(150.0f, 50.0f, 10.0f, 0.0f));
  NV_CHECK(approx(node(host, kScroll).scroll_x, 180.0, 0.5));
  NV_CHECK(host.pending_scroll_snap_node() == 0u);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  app.on_event = [&](ScriptedApp& a, const h::testing::RecordedEvent& e) {
    if (e.ev.node == kScroll && h::is_interaction_event(e.ev, NV_INTERACTION_EVENT_POINTER_MOVE)) {
      a.w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 140.0f);
      a.w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
    }
  };
  app.events.clear();
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 120.0f, 50.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_MOVE, 130.0f, 50.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 130.0f, 50.0f, 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u);
  NV_CHECK(approx(node(host, kScroll).scroll_x, 140.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
  app.on_event = nullptr;

  // Touch drag arms `drag_snap_node_`, and an intervening declarative `requested_scroll_seq` clears it.
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
  flush(host);
  app.events.clear();
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_DOWN, 250.0f, 50.0f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 1u);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_MOVE, 70.0f, 50.0f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 1u);
  const float dragged_x = node(host, kScroll).scroll_x;
  NV_CHECK(dragged_x > 100.0f && dragged_x < 250.0f);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, dragged_x);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
  flush(host);
  (void)host.pointer(NV_INTERACTION_EVENT_POINTER_UP, 70.0f, 50.0f, 7u, NV_POINTER_TYPE_TOUCH, 0u, 0u);
  NV_CHECK(approx(node(host, kScroll).scroll_x, dragged_x, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
}

}  // namespace

void nv_test_win_canvas_scroll_and_windows() {
  test_canvas_nodes();
  test_scroll_containers();
  test_scroll_paging_and_snap();
  test_scrollbar_thumbs();
  test_paired_lifecycle();
#if defined(NV_RUNTIME_TEST_HAS_WIRE)
  test_paired_round_trip();
#endif
  test_window_manager();
}
