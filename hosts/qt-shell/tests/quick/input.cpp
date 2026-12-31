// Qt Quick host input: picking (z-index, clips, hidden nodes, scroll offsets), press / release /
// link activation, hover enter / move / leave with node-local points, cursors, self-removing
// press targets, wheel scrolling with chaining and programmatic scroll applied once, and
// controlled text inputs (typing, echo / transform / reject, caret keys, max length, secure,
// read-only, submit vs. newline, IME composition, Tab traversal, focus / blur).
#include "nv_host_modules.generated.h"
#include "helpers.hpp"

#if NV_MOD_TEXT_INPUT
#include <nv/text_input/qt/component.hpp>
#endif

#include <QInputMethodEvent>

#include <cctype>
#include <chrono>
#include <thread>

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;

void test_pointer_hover_links_and_picking() {
  constexpr uint32_t kHover = 2u, kLink = 3u, kPressLink = 4u, kSelfRemove = 5u, kUnder = 6u, kOver = 7u,
                     kHidden = 8u, kClip = 9u, kOutside = 10u, kText = 11u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_ROW);
  w.set(1u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_ALIGN_ITEMS, NV_ALIGN_ITEMS_FLEX_START);
  w.create(kHover);
  size_node(w, kHover, 50.0f, 20.0f);
  subscribe(w, kHover,
            {NV_INTERACTION_EVENT_POINTER_ENTER, NV_INTERACTION_EVENT_POINTER_LEAVE,
             NV_INTERACTION_EVENT_POINTER_MOVE, NV_INTERACTION_EVENT_POINTER_DOWN,
             NV_INTERACTION_EVENT_POINTER_UP});
  w.set(kHover, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_GRAB);
  text_node(w, kLink, "docs");
  w.set(kLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  w.set(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_POINTER);
  subscribe(w, kLink, {NV_INTERACTION_EVENT_PRESS});
  text_node(w, kPressLink, "app");
  w.set(kPressLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  subscribe(w, kPressLink, {NV_INTERACTION_EVENT_PRESS});
  w.create(kSelfRemove);
  size_node(w, kSelfRemove, 30.0f, 30.0f);
  subscribe(w, kSelfRemove, {NV_INTERACTION_EVENT_PRESS});
  // kOver (z 1) overlaps kUnder via a negative margin: it takes the press.
  w.create(kUnder);
  size_node(w, kUnder, 40.0f, 40.0f);
  subscribe(w, kUnder, {NV_INTERACTION_EVENT_PRESS});
  w.create(kOver);
  size_node(w, kOver, 40.0f, 40.0f);
  w.set(kOver, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_LEFT, h::length_points(-20.0f));
  w.set(kOver, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u);
  subscribe(w, kOver, {NV_INTERACTION_EVENT_PRESS});
  w.create(kHidden);  // invisible nodes take no hits
  size_node(w, kHidden, 30.0f, 30.0f);
  w.set(kHidden, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
  subscribe(w, kHidden, {NV_INTERACTION_EVENT_PRESS});
  w.create(kClip);  // its child sticks out of the clip: not hittable outside
  size_node(w, kClip, 30.0f, 30.0f);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  w.set(kClip, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_HIDDEN);
  w.create(kOutside);
  size_node(w, kOutside, 30.0f, 120.0f);
  subscribe(w, kOutside, {NV_INTERACTION_EVENT_PRESS});
  const uint32_t clipped[] = {kOutside};
  w.set_children(kClip, clipped);
  text_node(w, kText, "plain");
  w.set(kText, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CURSOR, NV_CURSOR_KIND_TEXT);
  const uint32_t kids[] = {kHover, kLink, kPressLink, kSelfRemove, kUnder, kOver, kHidden, kClip, kText};
  w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (h::is_interaction_event(e.ev, NV_INTERACTION_EVENT_PRESS) && e.ev.node == kSelfRemove) {
      a.w.remove(kSelfRemove);
      const uint32_t rest[] = {kHover, kLink, kPressLink, kUnder, kOver, kHidden, kClip, kText};
      a.w.set_children(1u, rest);
    }
  };

  QuickHarness q(QSize(600, 200));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));

  // Picking: z-index, hidden, clipped, empty space.
  const QRectF under = item.nodeRect(kUnder), over = item.nodeRect(kOver);
  NV_CHECK(over.left() < under.right());
  const QPointF overlap((over.left() + under.right()) / 2.0, 10.0);
  NV_CHECK(item.hitTestNode(overlap) == kOver);
  NV_CHECK(item.hitTestNode(QPointF(under.left() + 2.0, 10.0)) == kUnder);
  NV_CHECK(item.hitTestNode(q.center(kHidden)) != kHidden);
  const QRectF clip = item.nodeRect(kClip);
  NV_CHECK(item.hitTestNode(QPointF(clip.center().x(), 10.0)) == kOutside);
  NV_CHECK(item.hitTestNode(QPointF(clip.center().x(), 80.0)) != kOutside);  // beyond the clip
  NV_CHECK(item.hitTestNode(QPointF(590.0, 190.0)) == 0u);  // empty space: no node
  NV_CHECK(item.hitTestNode(QPointF(item.nodeRect(kLink).center()), true) == kLink);  // links are interactive

  q.click(overlap);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kOver) == 1u &&
            app.count(NV_INTERACTION_EVENT_PRESS, kUnder) == 0u);
  q.click(q.center(kHidden));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kHidden) == 0u);
  // Press on one node, release on another: no activation.
  q.press(q.center(kUnder) - QPointF(10, 0));
  q.release(QPointF(590.0, 190.0));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kUnder) == 0u);
  // Pointer down / up resolved by the core pointer stage carry surface points (W3C clientX / Y).
  const QRectF hover = item.nodeRect(kHover);
  const QPointF down_at = hover.topLeft() + QPointF(5, 6);
  q.click(down_at);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_DOWN, kHover) == 1u &&
            app.count(NV_INTERACTION_EVENT_POINTER_UP, kHover) == 1u);
  NV_CHECK(h::event_payload_f32(app.last(NV_INTERACTION_EVENT_POINTER_DOWN)->ev, 0u) == float(down_at.x()) &&
            h::event_payload_f32(app.last(NV_INTERACTION_EVENT_POINTER_UP)->ev, 1u) == float(down_at.y()));

  // Hover: the press already entered kHover (core emits `PointerEnter` on the down sample, W3C
  // `pointerover` / `pointerenter` before `pointerdown`), so the moves add no second enter.
  q.move(hover.topLeft() + QPointF(3, 4));
  q.move(hover.topLeft() + QPointF(7, 8));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kHover) == 1u &&
            app.count(NV_INTERACTION_EVENT_POINTER_MOVE, kHover) >= 2u);
  NV_CHECK(h::event_payload_f32(app.last(NV_INTERACTION_EVENT_POINTER_ENTER)->ev, 0u) == float(down_at.x()) &&
            h::event_payload_f32(app.last(NV_INTERACTION_EVENT_POINTER_MOVE)->ev, 1u) == float(hover.top() + 8.0));
  NV_CHECK(item.cursor().shape() == Qt::OpenHandCursor);
  q.move(q.center(kLink));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 1u &&
            item.cursor().shape() == Qt::PointingHandCursor);
  q.move(q.center(kText));
  NV_CHECK(item.cursor().shape() == Qt::IBeamCursor);
  q.move(QPointF(590.0, 190.0));
  NV_CHECK(item.cursor().shape() == Qt::ArrowCursor);
  q.move(hover.center());
  QEvent leave(QEvent::Leave);
  QCoreApplication::sendEvent(&q.window, &leave);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_POINTER_ENTER, kHover) == 2u &&
            app.count(NV_INTERACTION_EVENT_POINTER_LEAVE, kHover) == 2u);

  // Pressable links dispatch Press to the app.
  q.click(q.center(kLink));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kLink) == 1u);
  q.click(q.center(kPressLink));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kPressLink) == 1u);

  // A press handler removing its own node: the record dies, nothing dangles.
  q.click(q.center(kSelfRemove));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kSelfRemove) == 1u && item.nodeRect(kSelfRemove).isNull());
  NV_CHECK(item.nodeCount() == 9u);
  (void)q.grab();
  NV_CHECK(q.sg(kSelfRemove) == nullptr);
}

void test_wheel_and_programmatic_scroll() {
  constexpr uint32_t kOuter = 2u, kInner = 3u, kInnerContent = 4u, kMarker = 5u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kOuter);  // 200x100 scroll view holding a 200x60 inner scroller and a marker at y 250
  w.attach(kOuter, NV_TABLE_SCROLL_DESC);
  size_node(w, kOuter, 200.0f, 100.0f);
  subscribe(w, kOuter, {NV_SCROLL_EVENT_SCROLL});
  w.create(kInner);
  w.attach(kInner, NV_TABLE_SCROLL_DESC);
  size_node(w, kInner, 200.0f, 60.0f);
  subscribe(w, kInner, {NV_SCROLL_EVENT_SCROLL});
  w.create(kInnerContent);
  size_node(w, kInnerContent, 200.0f, 100.0f);
  const uint32_t inner[] = {kInnerContent};
  w.set_children(kInner, inner);
  w.create(kMarker);
  size_node(w, kMarker, 200.0f, 50.0f);
  w.set(kMarker, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_MARGIN_TOP, h::length_points(190.0f));
  w.set(kMarker, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 0, 255));
  const uint32_t outer[] = {kInner, kMarker};
  w.set_children(kOuter, outer);
  const uint32_t kids[] = {kOuter};
  w.set_children(1u, kids);

  QuickHarness q(QSize(200, 200));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  NV_CHECK(!same_rgb(q.at(100, 60), 0, 0, 255));  // the marker (y 250) is scrolled out
  // Verify initial newly-subscribed `Scroll(0, 0)` snapshot emitted on mount, then clear for wheel counts.
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kOuter) == 1u &&
           app.count(NV_SCROLL_EVENT_SCROLL, kInner) == 1u);
  app.events.clear();

  // Wheel over the inner scroller: it scrolls first (to its 40px end), then the outer one.
  q.wheel(QPointF(100, 30), QPoint(0, -30));
  NV_CHECK(approx(item.scrollOffsetForNode(kInner).y(), 30.0, 0.01) && item.scrollOffsetForNode(kOuter).isNull());
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kInner) == 1u &&
            approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 3u), 100.0));
  q.wheel(QPointF(100, 30), QPoint(0, -30));
  NV_CHECK(approx(item.scrollOffsetForNode(kInner).y(), 40.0, 0.01));  // clamped (10px consumed, 20px chains out)
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 20.0, 0.01) &&
            app.count(NV_SCROLL_EVENT_SCROLL, kOuter) == 1u);
  q.wheel(QPointF(100, 30), QPoint(0, -30));                         // inner at its end: full 30px chains out
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 50.0, 0.01) &&
            app.count(NV_SCROLL_EVENT_SCROLL, kOuter) == 2u);
  // Angle deltas (one notch = 48 px) over the outer view, clamped to content 300 - viewport 100.
  q.wheel(QPointF(100, 90), QPoint(), QPoint(0, -600));
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 200.0, 0.01));
  NV_CHECK(approx(item.nodeRect(kMarker).y(), 50.0, 0.5));  // content y 250, shifted by the offset
  NV_CHECK(same_rgb(q.at(100, 75), 0, 0, 255));              // painted at its scrolled place
  NV_CHECK(!same_rgb(q.at(100, 120), 0, 0, 255));            // clipped by the outer viewport
  // The runtime agrees, and picking honours the offset.
  NV_CHECK(approx(item.host().scroll_by(kOuter, 0.0f, 0.0f)->y(), 200.0, 0.01));
  NV_CHECK(item.hitTestNode(QPointF(100, 75)) == kMarker);

  // Programmatic scroll: sequence-gated, applied once, clamped, never echoed as a Scroll event.
  const size_t outer_events = app.count(NV_SCROLL_EVENT_SCROLL, kOuter);
  w.set_f32(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 10.0f);
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 10.0, 0.01));
  q.wheel(QPointF(100, 90), QPoint(0, -20));  // the user scrolls away; unrelated frames keep it
  w.set(kMarker, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(0, 255, 0));
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 30.0, 0.01));
  // Repeat jump to 10.0 via seq 2, then 0 -> 1 reset re-triggers.
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 10.0, 0.01));
  q.wheel(QPointF(100, 90), QPoint(0, -15));
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 0u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 25.0, 0.01));
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 10.0, 0.01));
  w.set_f32(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 5000.0f);
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 3u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 200.0, 0.5));
  // The 2 user wheels, and the request that ended before 5000: the app does not know where that is.
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kOuter) == outer_events + 3u &&
           approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), 200.0, 0.5));
  // Wheel over non-scrollable space (below the 100px viewport) scrolls nothing.
  const size_t all_scrolls = app.count(NV_SCROLL_EVENT_SCROLL);
  q.wheel(QPointF(100, 150), QPoint(0, 30));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL) == all_scrolls &&
            approx(item.scrollOffsetForNode(kOuter).y(), 200.0, 0.5));
  // OverscrollBehavior::Contain blocks inner -> outer chaining.
  w.set(kInner, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_OVERSCROLL_BEHAVIOR_Y, NV_OVERSCROLL_BEHAVIOR_CONTAIN);
  w.set_f32(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_Y, 0.0f);
  w.set(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 4u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 0.0, 0.01));
  q.wheel(QPointF(100, 30), QPoint(0, -30));  // inner at bottom + Contain: must NOT chain to outer
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 0.0, 0.01));

  // Shift+Wheel on horizontal scroller: discrete angleDelta swaps vertical -> horizontal, while
  // touchpad pixelDelta + Shift must NOT swap vertical frames into horizontal motion.
  w.set(kInner, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  size_node(w, kInnerContent, 500.0f, 50.0f);
  w.set_f32(kInner, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kInner, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 5u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kInner).x(), 0.0, 0.01));
  q.wheel(QPointF(100, 30), QPoint(0, -40), QPoint(0, -120), Qt::ShiftModifier);  // pixelDelta present -> no swap (chains vertically to outer)
  NV_CHECK(approx(item.scrollOffsetForNode(kInner).x(), 0.0, 0.01));
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 40.0, 0.5));
  q.wheel(QPointF(100, 10), QPoint(0, 0), QPoint(0, -120), Qt::ShiftModifier);  // discrete wheel inside kInner -> swaps to +48px X
  NV_CHECK(approx(item.scrollOffsetForNode(kInner).x(), 48.0, 0.5));
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 40.0, 0.5));

  // Qt Quick ScrollEvent::Prepare: unsubscribed -> false; subscribed -> dispatches without moving offset,
  // wheel triggers lookahead prepare, and disabled target/ancestor suppresses prepare.
  NV_CHECK(!item.host().dispatch_scroll_prepare(kOuter, 0.0f, 100.0f, 200.0f, 100.0f));
  w.set_events(kOuter, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_PREPARE);
  flush(item.host());
  NV_CHECK(!item.host().dispatch_scroll_prepare(kOuter, std::nanf(""), 0.0f, 100.0f, 100.0f));
  NV_CHECK(item.host().dispatch_scroll_prepare(kOuter, 0.0f, 120.0f, 200.0f, 100.0f));
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kOuter) == 1u);
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 40.0, 0.5));

  const size_t preps_before_wheel = app.count(NV_SCROLL_EVENT_PREPARE, kOuter);
  q.wheel(QPointF(100, 90), QPoint(0, -20));
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 60.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_PREPARE, kOuter) == preps_before_wheel + 1u);

  // Disabled target and disabled root reject dispatch_scroll_prepare.
  w.set_bool(kOuter, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(item.host());
  NV_CHECK(!item.host().dispatch_scroll_prepare(kOuter, 0.0f, 120.0f, 200.0f, 100.0f));
  w.set_bool(kOuter, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(item.host());
  NV_CHECK(!item.host().dispatch_scroll_prepare(kOuter, 0.0f, 120.0f, 200.0f, 100.0f));
  w.set_bool(1u, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  flush(item.host());

  // Qt Quick PendingScrollQueue: direct dispatch_scroll updates offset & emits Scroll cleanly.
  const size_t scrolls_before_direct = app.count(NV_SCROLL_EVENT_SCROLL, kOuter);
  NV_CHECK(item.host().dispatch_scroll(kOuter, 0.0f, 95.0f, 200.0f, 300.0f));
  NV_CHECK(approx(item.scrollOffsetForNode(kOuter).y(), 95.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kOuter) == scrolls_before_direct + 1u);
}

void test_text_inputs_keys_ime_and_focus() {
  constexpr uint32_t kEcho = 2u, kUpper = 3u, kReject = 4u, kNotes = 5u, kSecret = 6u, kButton = 7u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  const auto mark_text_input = [&](uint32_t id) {
    w.set_bool(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
    w.set_bool(id, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS, true);
  };
  w.create(kEcho);
  size_node(w, kEcho, 200.0f, 24.0f);
  mark_text_input(kEcho);
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "hello");
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_PLACEHOLDER, "Na\x01me");
  w.set(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MAX_LENGTH, 8u);
  w.create(kUpper);
  size_node(w, kUpper, 200.0f, 24.0f);
  mark_text_input(kUpper);
  w.attach(kUpper, NV_TABLE_TEXT_INPUT_DESC);
  w.create(kReject);
  size_node(w, kReject, 200.0f, 24.0f);
  mark_text_input(kReject);
  (void)w.set_str(kReject, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "fixed");
  w.create(kNotes);
  size_node(w, kNotes, 200.0f, 48.0f);
  mark_text_input(kNotes);
  w.set_bool(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_MULTILINE, true);
  (void)w.set_str(kNotes, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "a\r\nb\tc");
  w.create(kSecret);
  size_node(w, kSecret, 200.0f, 24.0f);
  mark_text_input(kSecret);
  w.set_bool(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_SECURE, true);
  w.set_bool(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_READ_ONLY, true);
  (void)w.set_str(kSecret, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "pw\x7fx");
  w.create(kButton);
  size_node(w, kButton, 60.0f, 24.0f);
  w.set_bool(kButton, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  subscribe(w, kButton, {NV_INTERACTION_EVENT_PRESS, NV_INTERACTION_EVENT_FOCUS, NV_INTERACTION_EVENT_BLUR});
  const uint32_t kids[] = {kEcho, kUpper, kReject, kNotes, kSecret, kButton};
  w.set_children(1u, kids);
  app.on_event = [](ScriptedApp& a, const RecordedEvent& e) {
    if (!nv::text_input::is_text_input_event(e.ev, NV_TEXT_INPUT_EVENT_CHANGE) || e.ev.node == kReject) return;
    std::string v = e.text;
    if (e.ev.node == kUpper) {
      for (char& c : v) c = static_cast<char>(std::toupper(static_cast<unsigned char>(c)));
    }
    (void)a.w.set_str(e.ev.node, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, v);
  };

  QuickHarness q(QSize(300, 240));
  ProbeItem& item = *q.item;
  nv::host_modules::register_component_plugins(item.host());
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  spin();
#if !NV_MOD_TEXT_INPUT
  // Without `text-input`, mark `kEcho` as a plain focusable control so Tab/Backtab traversal stays covered.
  w.set_bool(kEcho, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  flush(item.host());
  NV_CHECK(item.childItems().isEmpty());
  // Button focus, Tab/Backtab, Space activation, empty-click blur, and losing item focus stay covered
  // even when `text-input` is omitted from `NV_MODULES`.
  q.click(q.center(kButton));
  NV_CHECK(item.focusedNodeId() == kButton && app.count(NV_INTERACTION_EVENT_FOCUS, kButton) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kButton) == 1u);
  q.key(Qt::Key_Space, QStringLiteral(" "));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kButton) == 2u);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kEcho && app.count(NV_INTERACTION_EVENT_BLUR, kButton) == 1u);
  q.key(Qt::Key_Backtab);
  NV_CHECK(item.focusedNodeId() == kButton);
  q.click(QPointF(290, 230));
  NV_CHECK(item.focusedNodeId() == 0u && app.count(NV_INTERACTION_EVENT_BLUR, kButton) == 2u);
  q.click(q.center(kButton));
  NV_CHECK(item.focusedNodeId() == kButton);
  item.setFocus(false);
  spin();
  NV_CHECK(item.focusedNodeId() == 0u && app.count(NV_INTERACTION_EVENT_BLUR, kButton) == 3u);
  return;
#else
  NV_CHECK(item.nodeText(kEcho) == "hello" && item.nodeText(kNotes) == "a\nb c" && item.nodeText(kSecret) == "pwx");
  NV_CHECK(item.accessibilityInfoForNodeId(kEcho)->role == QAccessible::EditableText);
  NV_CHECK(item.accessibilityInfoForNodeId(kEcho)->placeholder == "Name");

  // Click focuses (caret at the end); typing echoes; the app's echo never fights the caret.
  q.click(q.center(kEcho));
  NV_CHECK(item.focusedNodeId() == kEcho && item.hasActiveFocus());
  NV_CHECK(item.inputMethodQuery(Qt::ImEnabled).toBool() && item.inputMethodQuery(Qt::ImCursorPosition).toInt() == 5);
  q.type(QStringLiteral("a"));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "helloa");
  q.key(Qt::Key_Home);
  q.type(QStringLiteral("x"));
  NV_CHECK(item.nodeText(kEcho) == "xhelloa" && item.inputMethodQuery(Qt::ImCursorPosition).toInt() == 1);
  q.key(Qt::Key_Delete);  // removes 'h'
  q.key(Qt::Key_End);
  q.key(Qt::Key_Backspace);
  NV_CHECK(item.nodeText(kEcho) == "xello" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "xello");
  q.key(Qt::Key_Left);
  q.key(Qt::Key_Right);
  q.key(Qt::Key_Right);  // clamped at the end
  NV_CHECK(item.inputMethodQuery(Qt::ImCursorPosition).toInt() == 5);
  // Max length 8: extra characters are cut, the app sees at most 8.
  q.type(QStringLiteral("123456"));
  NV_CHECK(item.nodeText(kEcho) == "xello123" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "xello123");
  // Control characters typed are dropped; an app value replaces the text without an echo.
  const size_t edits = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho);
  q.key(Qt::Key_Escape, QString(QChar(0x1b)));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == edits);
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "reset");
  flush(item.host());
  NV_CHECK(item.nodeText(kEcho) == "reset" && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == edits);
  q.key(Qt::Key_Return, QStringLiteral("\r"));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT)->text == "reset");

  // IME: composition emits CompositionStart/Update/End, is not clobbered by app updates, commits,
  // and aborts cleanly on focus change.
  QInputMethodEvent preedit(QStringLiteral("ni"), {});
  QCoreApplication::sendEvent(&item, &preedit);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == edits);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kEcho) == 1u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE)->text == "ni");
  (void)w.set_str(kEcho, NV_TABLE_TEXT_INPUT_DESC, NV_TABLE_TEXT_INPUT_VALUE, "app?");
  flush(item.host());
  NV_CHECK(item.nodeText(kEcho) == "reset");
  QInputMethodEvent commit;
  commit.setCommitString(QStringLiteral("你"));
  QCoreApplication::sendEvent(&item, &commit);
  NV_CHECK(item.nodeText(kEcho) == "reset你" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "reset你");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEcho) == 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END)->text == "你");

  // IME `replacementStart` / `replacementLength` replaces surrounding text (and deletes when commit is empty).
  QInputMethodEvent repl;
  repl.setCommitString(QStringLiteral("好"), -1, 1);  // replaces trailing "你" with "好"
  QCoreApplication::sendEvent(&item, &repl);
  NV_CHECK(item.nodeText(kEcho) == "reset好" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "reset好");
  QInputMethodEvent del_only;
  del_only.setCommitString(QString(), -1, 1);  // deletes trailing "好" without inserting text
  QCoreApplication::sendEvent(&item, &del_only);
  NV_CHECK(item.nodeText(kEcho) == "reset" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "reset");

  // Focus blur during active composition emits CompositionEnd and never leaves composing stuck;
  // Tab during active IME composition must NOT steal focus from the composing input.
  QInputMethodEvent preedit2(QStringLiteral("ha"), {});
  QCoreApplication::sendEvent(&item, &preedit2);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_START, kEcho) == 2u);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kEcho);  // IME owns Tab while composing
  // Simultaneous commit + next preedit retains committed text without mid-composition TextChange,
  // then flushes cleanly when composition cancels/ends.
  const size_t before_simul = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho);
  QInputMethodEvent simul(QStringLiteral("ma"), {});
  simul.setCommitString(QStringLiteral("漢"));
  QCoreApplication::sendEvent(&item, &simul);
  NV_CHECK(item.nodeText(kEcho) == "reset漢");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == before_simul);  // deferred while composing
  q.click(q.center(kUpper));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_COMPOSITION_END, kEcho) == 2u);
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kEcho) == before_simul + 1u &&
            app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "reset漢");

  // Transforming and rejecting apps.
  q.type(QStringLiteral("qw"));
  NV_CHECK(item.nodeText(kUpper) == "QW" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "Qw");
  q.click(q.center(kReject));
  q.type(QStringLiteral("s"));  // rejected: the app's value is shown again (no echo of the revert)
  const size_t rejected = app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kReject);
  NV_CHECK(item.nodeText(kReject) == "fixed" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "fixeds");
  q.type(QStringLiteral("t"));
  NV_CHECK(item.nodeText(kReject) == "fixed" && app.last(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE)->text == "fixedt");
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kReject) == rejected + 1u);

  // Multi-line: Return inserts a newline, no submit.
  q.click(q.center(kNotes));
  q.key(Qt::Key_Return, QStringLiteral("\r"));
  q.type(QStringLiteral("d"));
  NV_CHECK(item.nodeText(kNotes) == "a\nb c\nd" && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT, kNotes) == 0u);
  NV_CHECK(item.inputMethodQuery(Qt::ImHints).toInt() & Qt::ImhMultiLine);

  // Secure + read-only: focusable, hidden-text hints, typing ignored.
  q.click(q.center(kSecret));
  NV_CHECK(item.focusedNodeId() == kSecret && !item.inputMethodQuery(Qt::ImEnabled).toBool());
  NV_CHECK(item.inputMethodQuery(Qt::ImHints).toInt() & Qt::ImhHiddenText);
  q.type(QStringLiteral("zz"));
  NV_CHECK(item.nodeText(kSecret) == "pwx" && app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_CHANGE, kSecret) == 0u);

  // Tab traversal in tree order, wrapping; focus / blur events; Space activates the button.
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kButton && app.count(NV_INTERACTION_EVENT_FOCUS, kButton) == 1u);
  q.key(Qt::Key_Space, QStringLiteral(" "));
  NV_CHECK(app.count(NV_INTERACTION_EVENT_PRESS, kButton) == 1u);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kEcho && app.count(NV_INTERACTION_EVENT_BLUR, kButton) == 1u);
  q.key(Qt::Key_Backtab);
  NV_CHECK(item.focusedNodeId() == kButton);
  // Clicking empty space clears focus; losing item focus blurs too.
  q.click(QPointF(290, 230));
  NV_CHECK(item.focusedNodeId() == 0u && app.count(NV_INTERACTION_EVENT_BLUR, kButton) == 2u);
  q.click(q.center(kButton));
  NV_CHECK(item.focusedNodeId() == kButton);
  item.setFocus(false);
  spin();
  NV_CHECK(item.focusedNodeId() == 0u && app.count(NV_INTERACTION_EVENT_BLUR, kButton) == 3u);
  // Text inputs are painted by the `nv::text_input_qt` child item: each edit repaints only its
  // own `QQuickPaintedItem` without triggering core `NvQtQuickItem` text rasterization.
  (void)q.grab();
  const uint64_t text_rasters = item.sceneGraphStats().textRasterizations;
  const uint64_t paints_before = nv::text_input_qt::quick_paint_count_for_node(item, kEcho);
  NV_CHECK(paints_before >= 1u);
  q.click(q.center(kEcho));
  q.type(QStringLiteral("!"));
  (void)q.grab();
  NV_CHECK(item.sceneGraphStats().textRasterizations == text_rasters);
  NV_CHECK(nv::text_input_qt::quick_paint_count_for_node(item, kEcho) >= paints_before + 1u);

  // KeyDown::prevent_default parity on Qt Quick: suppresses Tab, Shift+Tab, Enter (Submit &
  // multiline newline), Ctrl+Z, and typing while never swallowing active IME composition.
  subscribe(w, kEcho, {NV_INTERACTION_EVENT_KEY_DOWN});
  subscribe(w, kNotes, {NV_INTERACTION_EVENT_KEY_DOWN});
  flush(item.host());
  q.click(q.center(kEcho));
  NV_CHECK(item.focusedNodeId() == kEcho);
  const QString echo_before = item.nodeText(kEcho);
  app.prevent_default_keys = true;
  app.events.clear();
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kEcho);
  q.key(Qt::Key_Backtab);
  NV_CHECK(item.focusedNodeId() == kEcho);
  q.key(Qt::Key_Return, QStringLiteral("\r"));
  NV_CHECK(app.count(NV_TABLE_TEXT_INPUT_KEY, NV_TEXT_INPUT_EVENT_SUBMIT, kEcho) == 0u);
  q.key(Qt::Key_Z, QString(), Qt::ControlModifier);
  q.type(QStringLiteral("q"));
  NV_CHECK(item.nodeText(kEcho) == echo_before);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN, kEcho) == 5u);
  NV_CHECK((app.last(NV_INTERACTION_EVENT_KEY_DOWN)->ev.flags & NV_EVENT_FLAG_IN_TEXT_INPUT) != 0u);
  // Active IME composition never swallows keys even when prevent_default_keys is true.
  QInputMethodEvent comp_pre(QStringLiteral("ka"), {});
  QCoreApplication::sendEvent(&item, &comp_pre);
  QKeyEvent comp_ret(QEvent::KeyPress, Qt::Key_Return, Qt::NoModifier, QStringLiteral("\r"));
  comp_ret.setAccepted(false);
  QCoreApplication::sendEvent(&item, &comp_ret);
  NV_CHECK(!comp_ret.isAccepted());
  NV_CHECK((app.last(NV_INTERACTION_EVENT_KEY_DOWN)->ev.flags & NV_EVENT_FLAG_COMPOSING) != 0u);
  QInputMethodEvent comp_end;
  comp_end.setCommitString(QStringLiteral("か"));
  QCoreApplication::sendEvent(&item, &comp_end);
  NV_CHECK(item.nodeText(kEcho) == echo_before + QStringLiteral("か"));
  // Multiline prevented Enter suppresses newline insertion.
  q.click(q.center(kNotes));
  const QString notes_before = item.nodeText(kNotes);
  q.key(Qt::Key_Return, QStringLiteral("\r"));
  NV_CHECK(item.nodeText(kNotes) == notes_before);
  // Unprevented Tab traverses focus normally.
  app.prevent_default_keys = false;
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kSecret);
#endif
}

void test_quick_tab_index_modal_trap_root_keys_and_links() {
  constexpr uint32_t kBtnA = 2u, kBtnB = 3u, kSkip = 4u, kLink = 5u, kModal = 6u, kModalBtn = 7u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  subscribe(w, 1u, {NV_INTERACTION_EVENT_KEY_DOWN, NV_INTERACTION_EVENT_KEY_UP});
  w.create(kBtnA);
  size_node(w, kBtnA, 60.0f, 24.0f);
  w.set_bool(kBtnA, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set(kBtnA, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX, 0u);
  w.create(kBtnB);
  size_node(w, kBtnB, 60.0f, 24.0f);
  w.set_bool(kBtnB, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set(kBtnB, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX, 1u);  // positive: visited first
  w.create(kSkip);
  size_node(w, kSkip, 60.0f, 24.0f);
  w.set_bool(kSkip, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  w.set(kSkip, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_TAB_INDEX,
        static_cast<uint32_t>(static_cast<uint16_t>(static_cast<int16_t>(-1))));
  w.create(kLink);
  size_node(w, kLink, 60.0f, 24.0f);
  w.set(kLink, NV_TABLE_ACCESSIBILITY_DESC, NV_TABLE_ACCESSIBILITY_ROLE, NV_ARIA_ROLE_LINK);
  w.set_bool(kLink, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  const uint32_t kids[] = {kBtnA, kBtnB, kSkip, kLink};
  w.set_children(1u, kids);

  QuickHarness q(QSize(240, 200));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));
  q.window.requestActivate();
  item.forceActiveFocus();
  spin();

  // Unfocused root key listener receives KeyDown / KeyUp when `focused_ == 0`.
  NV_CHECK(item.focusedNodeId() == 0u);
  QKeyEvent rkd(QEvent::KeyPress, Qt::Key_R, Qt::NoModifier, QStringLiteral("r"));
  QKeyEvent rku(QEvent::KeyRelease, Qt::Key_R, Qt::NoModifier, QStringLiteral("r"));
  QCoreApplication::sendEvent(&item, &rkd);
  QCoreApplication::sendEvent(&item, &rku);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_DOWN, 1u) == 1u);
  NV_CHECK(app.count(NV_INTERACTION_EVENT_KEY_UP, 1u) == 1u);

  // Positive `tab_index` visited first, negative `-1` skipped, link focusable, Space does NOT activate link.
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kBtnB);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kBtnA);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kLink);
  QKeyEvent sp(QEvent::KeyPress, Qt::Key_Space, Qt::NoModifier, QStringLiteral(" "));
  sp.setAccepted(false);
  QCoreApplication::sendEvent(&item, &sp);
  NV_CHECK(!sp.isAccepted());  // link ignores Space

  // Empty modal traps and consumes Tab without escaping to background buttons.
  w.create(kModal);
  size_node(w, kModal, 180.0f, 120.0f);
  // An open modal overlay: the runtime publishes it as the `topmost_modal` fact (the only modal scope).
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_LAYER, NV_OVERLAY_LAYER_MODAL);
  w.set(kModal, NV_TABLE_OVERLAY_DESC, NV_TABLE_OVERLAY_OPTIONS, NV_OVERLAY_FLAGS_OPEN);
  const uint32_t with_modal[] = {kBtnA, kBtnB, kSkip, kLink, kModal};
  w.set_children(1u, with_modal);
  flush(item.host());
  // Opening the modal takes focus off the inert background; Tab is consumed and never leaves it.
  const uint32_t modal_focus = item.focusedNodeId();
  NV_CHECK(modal_focus != kBtnA && modal_focus != kBtnB && modal_focus != kLink);
  QKeyEvent tab_empty(QEvent::KeyPress, Qt::Key_Tab, Qt::NoModifier);
  tab_empty.setAccepted(false);
  QCoreApplication::sendEvent(&item, &tab_empty);
  NV_CHECK(tab_empty.isAccepted() && item.focusedNodeId() == modal_focus);

  // Populated modal scopes Tab strictly inside the modal subtree.
  w.create(kModalBtn);
  size_node(w, kModalBtn, 60.0f, 24.0f);
  w.set_bool(kModalBtn, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_FOCUSABLE, true);
  const uint32_t mkids[] = {kModalBtn};
  w.set_children(kModal, mkids);
  flush(item.host());
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kModalBtn);
  q.key(Qt::Key_Tab);
  NV_CHECK(item.focusedNodeId() == kModalBtn);
}

void test_quick_scroll_paging_and_snap() {
  constexpr uint32_t kScroll = 2u, kContent = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  size_node(w, kScroll, 300.0f, 100.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
  w.create(kContent);
  size_node(w, kContent, 900.0f, 100.0f);
  const uint32_t sc_kids[] = {kContent};
  w.set_children(kScroll, sc_kids);
  const uint32_t root_kids[] = {kScroll};
  w.set_children(1u, root_kids);

  QuickHarness q(QSize(300, 100));
  ProbeItem& item = *q.item;
  NV_CHECK(item.host().attach_interface(&ScriptedApp::get_interface));

  const auto drain_settle = []() {
    for (int i = 0; i < 12; ++i) {
      QCoreApplication::processEvents();
      std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    QCoreApplication::processEvents();
  };

  // 1. Paging + Snap listener: wheel delta -180 px scrolls to +180 -> settles & snaps to 300.
  app.events.clear();
  q.wheel(QPointF(150.0, 50.0), QPoint(-180, 0));
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 300.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 1u);
  const auto* snap_ev = app.last(NV_SCROLL_EVENT_SNAP);
  NV_CHECK(snap_ev != nullptr && approx(h::event_payload_f32(snap_ev->ev, 0u), 300.0, 2.0) &&
           approx(h::event_payload_f32(snap_ev->ev, 2u), 900.0, 2.0));

  // 2. Programmatic scroll (`requested_scroll_seq`) emits zero snap events.
  app.events.clear();
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 600.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(item.host());
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 600.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 3. Paging without SNAP listener still snaps visually, emits zero snap events.
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
  flush(item.host());
  app.events.clear();
  q.wheel(QPointF(150.0, 50.0), QPoint(180, 0));  // 600 -> 420 -> snaps to 300
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 300.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 4. Non-paging with SNAP listener neither snaps nor emits snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, false);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
               NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
  flush(item.host());
  app.events.clear();
  q.wheel(QPointF(150.0, 50.0), QPoint(-120, 0));  // 300 -> 420 (stays 420)
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 420.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 5. Disabled paging container with SNAP listener emits zero snap events.
  w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, true);
  flush(item.host());
  app.events.clear();
  q.wheel(QPointF(150.0, 50.0), QPoint(-60, 0));
  drain_settle();
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // 6. Programmatic `requested_scroll_seq` inside wheel / pointer handler must NOT arm snap,
  //    and mouse hover move (`buttons == 0`) must NOT arm `drag_snap_node_`.
  w.set_bool(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_DISABLED, false);
  w.set_events(kScroll, NV_TABLE_INTERACTION_DESC, NV_TABLE_INTERACTION_EVENTS_WORD,
               NV_INTERACTION_EVENT_SET_POINTER_DOWN | NV_INTERACTION_EVENT_SET_POINTER_MOVE |
                   NV_INTERACTION_EVENT_SET_POINTER_UP);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(item.host());
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 0.0, 1.0));

  uint32_t next_seq = 3u;
  app.on_event = [&](ScriptedApp& a, const RecordedEvent& e) {
    if (e.ev.node == kScroll && h::is_scroll_event(e.ev, NV_SCROLL_EVENT_SCROLL)) {
      a.w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 180.0f);
      a.w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
    }
  };
  app.events.clear();
  q.wheel(QPointF(150.0, 50.0), QPoint(-10, 0));
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 180.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  app.on_event = [&](ScriptedApp& a, const RecordedEvent& e) {
    if (e.ev.node == kScroll && h::is_interaction_event(e.ev, NV_INTERACTION_EVENT_POINTER_MOVE)) {
      a.w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 140.0f);
      a.w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
    }
  };
  app.events.clear();
  q.move(QPointF(120.0, 50.0));  // hover (`buttons == 0`) triggers programmatic scroll to 140
  q.release(QPointF(120.0, 50.0));
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 140.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);

  // Dragging (`buttons != 0`) whose handler triggers programmatic scroll also must NOT arm drag snap.
  app.on_event = [&](ScriptedApp& a, const RecordedEvent& e) {
    if (e.ev.node == kScroll && h::is_interaction_event(e.ev, NV_INTERACTION_EVENT_POINTER_MOVE)) {
      a.w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 160.0f);
      a.w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, next_seq++);
    }
  };
  app.events.clear();
  q.press(QPointF(120.0, 50.0));
  q.mouse(QEvent::MouseMove, QPointF(130.0, 50.0), Qt::NoButton, Qt::LeftButton);
  q.release(QPointF(130.0, 50.0));
  drain_settle();
  NV_CHECK(approx(item.scrollOffsetForNode(kScroll).x(), 160.0, 2.0));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SNAP, kScroll) == 0u);
  app.on_event = nullptr;
}

struct DestroyOnScrollApp {
  static constexpr uint32_t kScroll = 2u, kContent = 3u;
  h::Nv02Writer w;
  h::OwnedEvents emitted;
  h::OwnedEvents drained;
  bool mounted = false;
  static inline bool emit_on_scroll = false;

  static const void* get_interface(uint32_t id) {
    static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch_events, nullptr, nullptr};
    static const NvComponentApi kComp{&set_props, &drain_events};
    if (id == NV_IFACE_SURFACE) return &kSurface;
    if (id == NV_IFACE_COMPONENT) return &kComp;
    return nullptr;
  }
  static NvAppHandle create(uint32_t) { return new DestroyOnScrollApp(); }
  static void destroy(NvAppHandle h) { delete static_cast<DestroyOnScrollApp*>(h); }
  static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
    auto* self = static_cast<DestroyOnScrollApp*>(h);
    if (!self->mounted) {
      self->mounted = true;
      self->w.create(1u);
      self->w.create(kScroll);
      size_node(self->w, kScroll, 300.0f, 100.0f);
      self->w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
      self->w.set_bool(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_PAGING, true);
      self->w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD,
                         NV_SCROLL_EVENT_SET_SCROLL | NV_SCROLL_EVENT_SET_SNAP);
      self->w.create(kContent);
      size_node(self->w, kContent, 900.0f, 100.0f);
      const uint32_t sc_kids[] = {kContent};
      self->w.set_children(kScroll, sc_kids);
      const uint32_t root_kids[] = {kScroll};
      self->w.set_children(1u, root_kids);
    }
    if (!self->w.pending()) return NvBufferSlice{nullptr, 0u};
    const auto f = self->w.finish(frame_id);
    return NvBufferSlice{f.data(), f.size()};
  }
  static uint32_t dispatch_events(NvAppHandle h, NvEventBatch batch) {
    auto* self = static_cast<DestroyOnScrollApp*>(h);
    for (const NvEvent& ev : h::batch_events(batch)) {
      if (emit_on_scroll && h::is_scroll_event(ev, NV_SCROLL_EVENT_SCROLL) && ev.node == kScroll) {
        (void)self->emitted.push_custom(1u, kScroll, 0u, "destroy-item", {});
      }
    }
    return 0u;
  }
  static uint32_t set_props(NvAppHandle, const NvMapEntry*, uint32_t) { return 0u; }
  static NvEventBatch drain_events(NvAppHandle h) {
    auto* self = static_cast<DestroyOnScrollApp*>(h);
    self->drained.swap(self->emitted);
    self->emitted.clear();
    return self->drained.batch();
  }
};

void test_quick_wheel_scroll_end_reentrant_destroy() {
  DestroyOnScrollApp::emit_on_scroll = false;
  QuickHarness q(QSize(300, 100));
  bool destroyed = false;
  q.item->host().set_event_callback([&](NvEventBatch) {
    if (q.item != nullptr) {
      delete q.item;
      q.item = nullptr;
      destroyed = true;
    }
  });
  NV_CHECK(q.item->host().attach_interface(&DestroyOnScrollApp::get_interface));
  // First wheel arms `pending_snap_node_`.
  q.wheel(QPointF(150.0, 50.0), QPoint(-100, 0));
  NV_CHECK(!destroyed && q.item != nullptr);
  // `Qt::ScrollEnd` triggers outbound event whose callback deletes `NvQtQuickItem` synchronously
  // inside `impl_->wheel(...)`; `wheelEvent` must bail via `alive_token()` without touching `impl_`.
  DestroyOnScrollApp::emit_on_scroll = true;
  QWheelEvent end_ev(QPointF(150.0, 50.0), q.window.mapToGlobal(QPointF(150.0, 50.0)), QPoint(-20, 0), QPoint(),
                     Qt::NoButton, Qt::NoModifier, Qt::ScrollEnd, false);
  QCoreApplication::sendEvent(&q.window, &end_ev);
  NV_CHECK(destroyed && q.item == nullptr);
}

}  // namespace

void nv_test_qt_quick_input() {
  test_pointer_hover_links_and_picking();
  test_wheel_and_programmatic_scroll();
  test_quick_scroll_paging_and_snap();
  test_quick_wheel_scroll_end_reentrant_destroy();
  test_text_inputs_keys_ime_and_focus();
  test_quick_tab_index_modal_trap_root_keys_and_links();
}
