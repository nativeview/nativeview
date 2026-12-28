// GTK host: O(changed) reconciliation. Geometry-only changes (`moved_indices`) reach
// `Adapter::move` — position, size and scroll extents, no CSS / semantics / label work — while
// content changes keep a full `update`; parent-relative positions stay exact across reparents.
#include "helpers.hpp"

#include <string>
#include <vector>

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;

void set_height(h::Nv02Writer& w, uint32_t id, float height) {
  w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
  w.set_f32(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
}

void test_moves_skip_update_and_refresh_scroll_extents() {
  // ROOT -> [scroll(2, h=100)[a(3) h=30, b(4) h=40, c(5) h=50], p1(6, h=20, padding-top 20)[x(8)],
  //          p2(7, h=20)]
  constexpr uint32_t kScroll = 2u, kA = 3u, kB = 4u, kC = 5u, kP1 = 6u, kP2 = 7u, kX = 8u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  set_height(w, kScroll, 100.0f);
  for (const uint32_t id : {kA, kB, kC}) text_node(w, id, "row " + std::to_string(id));
  set_height(w, kA, 30.0f);
  set_height(w, kB, 40.0f);
  set_height(w, kC, 50.0f);
  w.set(kB, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(1, 2, 3));
  w.set_children(kScroll, std::vector<uint32_t>{kA, kB, kC});
  w.create(kP1);
  set_height(w, kP1, 20.0f);
  w.set(kP1, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_PADDING_TOP, h::length_points(20.0f));
  w.create(kP2);
  set_height(w, kP2, 20.0f);
  text_node(w, kX, "x");
  set_height(w, kX, 10.0f);
  w.set_children(kP1, std::vector<uint32_t>{kX});
  w.set_children(1u, std::vector<uint32_t>{kScroll, kP1, kP2});

  NvGtkHost host(GtkHostConfig{.width = 320.0f, .height = 400.0f});
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* scroll = host.widget_for_node_id(kScroll);
  GtkWidget* content = scroll_content(scroll);
  NV_CHECK(content != nullptr && GTK_IS_FIXED(content));
  GtkWidget* b = host.widget_for_node_id(kB);
  NV_CHECK(request_height(content) == 120);
  NV_CHECK(approx(child_position(content, b).second, 30.0, 0.1));

  // `a` grows: b and c only move. One update (a), two moves, no stylesheet rebuild.
  const uint64_t updates = host.reconcile_update_count();
  const uint64_t moves = host.reconcile_move_count();
  const std::string css = host.active_css();
  set_height(w, kA, 60.0f);
  flush(host);
  NV_CHECK(host.reconcile_update_count() - updates == 1u);
  NV_CHECK(host.reconcile_move_count() - moves == 2u);
  NV_CHECK(host.active_css() == css);
  NV_CHECK(host.widget_for_node_id(kB) == b);  // retained
  NV_CHECK(approx(child_position(content, b).second, 60.0, 0.1));
  NV_CHECK(approx(child_position(content, host.widget_for_node_id(kC)).second, 100.0, 0.1));
  NV_CHECK(request_height(content) == 150);  // extents follow moved children

  // Content + move: b gets a full update (new background) at its new position.
  set_height(w, kA, 30.0f);
  w.set(kB, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BACKGROUND, h::rgba(7, 8, 9));
  flush(host);
  NV_CHECK(host.active_css().find("rgba(7, 8, 9, 1)") != std::string::npos);
  NV_CHECK(approx(child_position(content, b).second, 30.0, 0.1));
  NV_CHECK(request_height(content) == 120);

  // Reparent with an unchanged absolute rect: x keeps y=120 but sits at 0 inside p2 (was 20 in p1).
  GtkWidget* x = host.widget_for_node_id(kX);
  GtkWidget* p2 = host.widget_for_node_id(kP2);
  NV_CHECK(approx(child_position(host.widget_for_node_id(kP1), x).second, 20.0, 0.1));
  w.set_children(kP2, std::vector<uint32_t>{kX});
  flush(host);
  NV_CHECK(gtk_widget_get_parent(x) == p2 && host.widget_for_node_id(kX) == x);
  NV_CHECK(approx(child_position(p2, x).second, 0.0, 0.1));

  // A removed child shrinks its scroll view's extent.
  w.remove(kC);
  w.set_children(kScroll, std::vector<uint32_t>{kA, kB});
  flush(host);
  NV_CHECK(request_height(content) == 70);
}

void test_rtl_scroll_viewport_shrink_two_seeks_and_direction_flips() {
  constexpr uint32_t kScroll = 2u, kChild = 3u;
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  w.create(1u);
  w.create(kScroll);
  w.attach(kScroll, NV_TABLE_SCROLL_DESC);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_BOTH);
  w.set_events(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_EVENTS_WORD, NV_SCROLL_EVENT_SET_SCROLL);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  set_height(w, kScroll, 100.0f);
  w.create(kChild);
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(600.0f));
  set_height(w, kChild, 400.0f);
  w.set_children(kScroll, std::vector<uint32_t>{kChild});
  w.set_children(1u, std::vector<uint32_t>{kScroll});

  NvGtkHost host(GtkHostConfig{.width = 320.0f, .height = 200.0f});
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* scroll = host.widget_for_node_id(kScroll);
  GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(scroll));
  NV_CHECK(hadj != nullptr);

  // Initial RTL allocation: 600px content in 200px viewport -> implicit logical 0 maps to phys 400.
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, 200.0, 200.0);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 400.0, 0.5));

  // 1. RTL -> LTR and LTR -> RTL direction flips BEFORE any nonzero seek (true implicit logical zero).
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 0.0, 0.5));
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 400.0, 0.5));

  // 2. Repeated 1px viewport shrinks (200 -> 199 -> 198 -> 197) -> phys 400 -> 401 -> 402 -> 403.
  for (int vp = 199; vp >= 197; --vp) {
    w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(static_cast<float>(vp)));
    flush(host);
    gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, static_cast<double>(vp),
                             static_cast<double>(vp));
    NV_CHECK(approx(gtk_adjustment_get_value(hadj), 600.0 - static_cast<double>(vp), 0.5));
  }

  // 3. Native-only post-allocation scrollbar gutter change (page_size 200 -> 184 with unchanged scene widths):
  //    re-anchors phys 400 -> 416 immediately, then a -150 seek applies immediately to phys 266!
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  flush(host);
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, 200.0, 200.0);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 400.0, 0.5));
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, 184.0, 184.0);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 416.0, 0.5));
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, -150.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 266.0, 0.5));

  // 4. Coalesced resize reversal (200 -> 150 -> 200 before GTK allocates -> unchanged native range):
  //    a subsequent seek (-100) still applies immediately without hanging!
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(150.0f));
  flush(host);
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(200.0f));
  flush(host);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, -100.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 2u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 316.0, 0.5));

  // 5. Multi-stage allocation + two seeks before allocation (content 600 -> 800, vp 150):
  //    intermediate (700, 150) then final (800, 150) both track authoritative logical target 0!
  w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(150.0f));
  w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(800.0f));
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, -150.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 3u);
  flush(host);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, 0.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 4u);
  flush(host);
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 700.0, 10.0, 150.0, 150.0);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 550.0, 0.5));
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 800.0, 10.0, 150.0, 150.0);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 650.0, 0.5));

  // 6. Native range shrink where GTK clamps `value` and emits `value-changed` BEFORE `changed`:
  //    logical -50 (phys 600 at max 650) -> shrink upper 800->600 (max 450): preserved at phys 400 (NOT clobbered to 0)
  //    with zero spurious user-scroll events!
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, -50.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 5u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 600.0, 0.5));
  const size_t ev_before_shrink = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  gtk_adjustment_set_upper(hadj, 600.0);  // clamps value 600 -> 450 and emits value-changed before changed
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 400.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_shrink);

  // 7. 3-stage unrepresentable-intermediate shrink (tests G_SIGNAL_NO_RECURSE restarted value-changed echo):
  //    max=650, logical=-150 (phys=500) -> intermediate max=100 (clamped to 100 -> reconciled to 0, NO_RECURSE restart!)
  //    -> final max=450: must restore phys=300 (NOT 350!) with ZERO spurious user-scroll events!
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 800.0, 10.0, 150.0, 150.0);
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, -150.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 6u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 500.0, 0.5));
  const size_t ev_before_3stage = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  gtk_adjustment_set_upper(hadj, 250.0);  // max=100: clamps phys 500->100, reconciles to 0, NO_RECURSE restarts echo
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 0.0, 0.5));
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, 150.0, 150.0);  // max=450
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 300.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_3stage);

  // 8. Opposite GTK signal order (`changed` FIRST at max=100, then separate `value-changed` at phys=0),
  //    followed by growth to max=450 -> phys=300 (zero spurious events!), then genuine user horizontal & vertical scroll.
  gtk_adjustment_configure(hadj, 500.0, 0.0, 800.0, 10.0, 150.0, 150.0);  // max=650, logical=-150, phys=500
  const size_t ev_before_opp = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  gtk_adjustment_configure(hadj, 0.0, 0.0, 250.0, 10.0, 150.0, 150.0);    // `changed` first -> max=100, phys=0
  g_signal_emit_by_name(hadj, "value-changed");                           // separate `value-changed` at phys=0
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, 150.0, 150.0);  // max=450
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 300.0, 0.5));
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_opp);

  // Genuine user horizontal movement to phys=250 (logical=-200): emits exactly 1 scroll event and persists across growth.
  gtk_adjustment_set_value(hadj, 250.0);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_opp + 1u);
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 800.0, 10.0, 150.0, 150.0);  // max=650 -> phys=450
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 450.0, 0.5));

  // 9. 2-axis regression: vertical scroll during a temporary horizontal shrink (max_x=100, phys_x=0)
  //    MUST preserve authoritative logical_x=-150 (NOT clobber runtime X to -100) AND retain native/runtime Y=40!
  GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(scroll));
  NV_CHECK(vadj != nullptr);
  gtk_adjustment_configure(vadj, 0.0, 0.0, 400.0, 10.0, 100.0, 100.0);
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 800.0, 10.0, 150.0, 150.0);  // max_x=650
  w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, -150.0f);
  w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 7u);
  flush(host);
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 500.0, 0.5));
  gtk_adjustment_set_upper(hadj, 250.0);  // temporary shrink: max_x=100, phys_x=0, logical_x retained at -150
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 0.0, 0.5));
  const size_t ev_before_vert = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  gtk_adjustment_set_value(vadj, 40.0);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_vert + 1u);
  NV_CHECK(approx(gtk_adjustment_get_value(vadj), 40.0, 0.5));
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 0u), -150.0, 0.5));
  NV_CHECK(approx(h::event_payload_f32(app.last(NV_SCROLL_EVENT_SCROLL)->ev, 1u), 40.0, 0.5));
  gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 600.0, 10.0, 150.0, 150.0);  // final max_x=450
  NV_CHECK(approx(gtk_adjustment_get_value(hadj), 300.0, 0.5));

  // 10. Fractional double-precision duplicate-emission check (phys=250.1 at max_x=450 -> zero spurious re-dispatch).
  const size_t ev_before_frac = app.count(NV_SCROLL_EVENT_SCROLL, kScroll);
  gtk_adjustment_set_value(hadj, 250.1);
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_frac + 1u);
  g_signal_emit_by_name(hadj, "value-changed");
  NV_CHECK(app.count(NV_SCROLL_EVENT_SCROLL, kScroll) == ev_before_frac + 1u);
}

void test_pre_allocation_seeks_ltr_and_rtl() {
  const auto run_case = [](uint32_t dir, float seek_x, double expected_phys) {
    constexpr uint32_t kScroll = 2u, kChild = 3u;
    ScriptedApp app;
    h::Nv02Writer& w = app.w;
    w.create(1u);
    w.create(kScroll);
    w.attach(kScroll, NV_TABLE_SCROLL_DESC);
    w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
    w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_DIRECTION, dir);
    w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(150.0f));
    set_height(w, kScroll, 100.0f);
    w.set_f32(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_X, seek_x);
    w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
    w.create(kChild);
    w.set(kChild, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(800.0f));
    set_height(w, kChild, 100.0f);
    w.set_children(kScroll, std::vector<uint32_t>{kChild});
    w.set_children(1u, std::vector<uint32_t>{kScroll});

    NvGtkHost host(GtkHostConfig{.width = 320.0f, .height = 200.0f});
    NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
    GtkWidget* scroll = host.widget_for_node_id(kScroll);
    GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(GTK_SCROLLED_WINDOW(scroll));
    NV_CHECK(hadj != nullptr);
    // Initial allocation arrives AFTER the seek was requested at max == 0:
    gtk_adjustment_configure(hadj, gtk_adjustment_get_value(hadj), 0.0, 800.0, 10.0, 150.0, 150.0);
    NV_CHECK(approx(gtk_adjustment_get_value(hadj), expected_phys, 0.5));
  };
  run_case(NV_DIRECTION_LTR, 150.0f, 150.0);
  run_case(NV_DIRECTION_RTL, -150.0f, 500.0);
}

void test_cross_parent_z_index_promotion() {
  constexpr uint32_t kRoot = 1u, kTabBar = 2u, kTab0 = 3u, kLabel0 = 4u, kTab1 = 5u, kPill = 6u,
                     kLabel1 = 7u, kScWrap = 8u, kTrapped = 9u, kClipWrap = 10u, kClipped = 11u;
  auto abs_box = [](h::Nv02Writer& w, uint32_t id, float x, float y, float width, float height) {
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE);
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_LEFT, h::length_points(x));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_INSET_TOP, h::length_points(y));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, h::length_points(width));
    w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, h::length_points(height));
  };
  ScriptedApp app;
  h::Nv02Writer& w = app.w;
  for (uint32_t id = kRoot; id <= kClipped; ++id) w.create(id);
  abs_box(w, kTabBar, 20.0f, 20.0f, 200.0f, 40.0f);
  w.set(kTabBar, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
  abs_box(w, kTab0, 0.0f, 0.0f, 100.0f, 40.0f);
  abs_box(w, kLabel0, 10.0f, 5.0f, 80.0f, 30.0f);
  w.set(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u);
  abs_box(w, kTab1, 100.0f, 0.0f, 100.0f, 40.0f);
  abs_box(w, kPill, 0.0f, 0.0f, 100.0f, 40.0f);
  w.set_f32(kPill, NV_TABLE_TRANSFORM_DESC, NV_TABLE_TRANSFORM_TRANSLATE_X, -100.0f);
  abs_box(w, kLabel1, 10.0f, 5.0f, 80.0f, 30.0f);
  w.set(kLabel1, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 1u);
  abs_box(w, kScWrap, 20.0f, 80.0f, 80.0f, 40.0f);
  w.set_f32(kScWrap, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OPACITY, 0.5f);
  abs_box(w, kTrapped, 10.0f, 5.0f, 60.0f, 30.0f);
  w.set(kTrapped, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 5u);
  abs_box(w, kClipWrap, 120.0f, 80.0f, 80.0f, 40.0f);
  w.set(kClipWrap, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  abs_box(w, kClipped, 10.0f, 5.0f, 60.0f, 30.0f);
  w.set(kClipped, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX, 3u);

  w.set_children(kRoot, std::vector<uint32_t>{kTabBar, kScWrap, kClipWrap});
  w.set_children(kTabBar, std::vector<uint32_t>{kTab0, kTab1});
  w.set_children(kTab0, std::vector<uint32_t>{kLabel0});
  w.set_children(kTab1, std::vector<uint32_t>{kPill, kLabel1});
  w.set_children(kScWrap, std::vector<uint32_t>{kTrapped});
  w.set_children(kClipWrap, std::vector<uint32_t>{kClipped});

  NvGtkHost host(GtkHostConfig{.width = 320.0f, .height = 160.0f});
  NV_CHECK(host.attach_interface(&ScriptedApp::get_interface));
  GtkWidget* tab_bar = host.widget_for_node_id(kTabBar);
  GtkWidget* tab0 = host.widget_for_node_id(kTab0);
  GtkWidget* tab1 = host.widget_for_node_id(kTab1);
  GtkWidget* label0 = host.widget_for_node_id(kLabel0);
  GtkWidget* label1 = host.widget_for_node_id(kLabel1);
  GtkWidget* sc_wrap = host.widget_for_node_id(kScWrap);
  GtkWidget* trapped = host.widget_for_node_id(kTrapped);
  GtkWidget* clip_wrap = host.widget_for_node_id(kClipWrap);
  GtkWidget* clipped = host.widget_for_node_id(kClipped);
  NV_CHECK(gtk_widget_get_parent(label0) == tab_bar && gtk_widget_get_parent(label1) == tab_bar);
  NV_CHECK(gtk_widget_get_parent(trapped) == sc_wrap && gtk_widget_get_parent(clipped) == clip_wrap);
  // GTK4 sibling paint order inside TabBar: Tab0 -> Tab1 -> Label0 -> Label1.
  NV_CHECK(gtk_widget_get_first_child(tab_bar) == tab0);
  NV_CHECK(gtk_widget_get_next_sibling(tab0) == tab1);
  NV_CHECK(gtk_widget_get_next_sibling(tab1) == label0);
  NV_CHECK(gtk_widget_get_next_sibling(label0) == label1);
  // Un-promoting: clearing Label0's z_index returns it to Tab0.
  w.set_none(kLabel0, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_Z_INDEX);
  flush(host);
  NV_CHECK(gtk_widget_get_parent(label0) == tab0 && gtk_widget_get_next_sibling(tab1) == label1);
}

}  // namespace

void nv_test_gtk_reconcile() {
  test_moves_skip_update_and_refresh_scroll_extents();
  test_rtl_scroll_viewport_shrink_two_seeks_and_direction_flips();
  test_pre_allocation_seeks_ltr_and_rtl();
  test_cross_parent_z_index_promotion();
}
